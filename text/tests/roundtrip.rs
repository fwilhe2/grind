// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Write it, read it back, get the same document — **loop C for text**, in two halves.
//!
//! The first half needs nothing installed: write with our writer, read with our reader, and
//! assert the meaning survived. It catches the whole class of bug where the writer emits
//! something the reader cannot get back — a lost space run, a list whose nesting did not
//! reconstruct, an escape that escaped twice.
//!
//! The second half is loop C proper, the same shape `sheet/tests/roundtrip.rs` has for
//! spreadsheets: put LibreOffice in the middle, in both directions.
//!
//! * **out** — build a document, write it, have LO convert it, read LO's output back, and
//!   assert we get the same document. Catches everything we emit that LO drops or reinterprets.
//! * **back** — take a Writer-authored file out of `sw/qa`, read it, write it, convert *that*,
//!   read it back, and assert it still matches what we first read. Catches the writer losing
//!   something the reader understood.
//!
//! The first half proves the writer is self-consistent; only the second proves it is *right*,
//! which is the difference that matters. It needs `soffice` on `PATH` and skips with a notice
//! without one; the "back" direction also wants `GRIND_LO_CORPUS`.
//!
//! Both halves are *semantic* round trips, not byte ones. The writer regenerates when it cannot
//! splice, so the bytes of a document read and written back are this writer's rather than the
//! original's — but what they *mean* must survive exactly.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use grind_text::model::{Block, BlockKind, Cell, Document, Run};
use grind_text::{CharStyle, Form, odf};

fn text(s: &str) -> Run {
    Run::Text {
        text: s.to_owned(),
        style: None,
        props: CharStyle::default(),
        href: None,
    }
}

fn styled(s: &str, props: CharStyle) -> Run {
    Run::Text {
        text: s.to_owned(),
        style: None,
        props,
        href: None,
    }
}

fn bold() -> CharStyle {
    let mut style = CharStyle::default();
    style.set_bold(true);
    style
}

fn italic() -> CharStyle {
    let mut style = CharStyle::default();
    style.set_italic(true);
    style
}

/// One block of a table cell: which cell, and what is in it.
fn cell(table: &str, row: u32, column: u32, text: &str) -> (BlockKind, Option<Cell>, Vec<Run>) {
    (
        BlockKind::Paragraph,
        Some(Cell::new(table, row, column)),
        vec![self::text(text)],
    )
}

/// Build a document from `(kind, cell, runs)` triples — [`build`] with the table axis.
fn build_cells(spec: Vec<(BlockKind, Option<Cell>, Vec<Run>)>) -> Document {
    // `empty`: a built document is exactly its spec, where a *new* one would carry the paragraph
    // `Document::default` starts with.
    let mut doc = Document::empty();
    for (kind, cell, runs) in spec {
        let id = doc.next_id();
        let mut block = Block::new(id, kind);
        block.cell = cell;
        block.runs = runs;
        doc.blocks.push(block);
    }
    doc.reindex_bookmarks();
    doc
}

/// Build a document from `(kind, runs)` pairs.
fn build(spec: Vec<(BlockKind, Vec<Run>)>) -> Document {
    let mut doc = Document::empty();
    for (kind, runs) in spec {
        let id = doc.next_id();
        let mut block = Block::new(id, kind);
        block.runs = runs;
        doc.blocks.push(block);
    }
    doc.reindex_bookmarks();
    doc
}

/// Write, read back, and compare what the two documents *mean*.
///
/// Ids are minted fresh by the reader, so they are excluded deliberately: an id is this
/// build's handle on a block, not something the file carries.
fn roundtrip(doc: &Document, form: Form) -> Document {
    let bytes = odf::write(doc, form).expect("writes");
    let back = odf::read(&bytes).expect("reads back what it just wrote");
    assert_eq!(
        back.blocks.len(),
        doc.blocks.len(),
        "block count survived\n--- wrote ---\n{}",
        String::from_utf8_lossy(&bytes)
    );
    for (a, b) in doc.blocks.iter().zip(&back.blocks) {
        assert_eq!(
            (&a.kind, a.text(), &a.style),
            (&b.kind, b.text(), &b.style),
            "block survived\n--- wrote ---\n{}",
            String::from_utf8_lossy(&bytes)
        );
    }
    back
}

fn both_forms(doc: &Document) {
    roundtrip(doc, Form::Flat);
    roundtrip(doc, Form::Package);
}

#[test]
fn paragraphs_and_headings_survive_both_forms() {
    let doc = build(vec![
        (BlockKind::Heading { level: 1 }, vec![text("Title")]),
        (BlockKind::Paragraph, vec![text("A paragraph.")]),
        (BlockKind::Heading { level: 3 }, vec![text("Deep")]),
        (BlockKind::Paragraph, vec![]),
    ]);
    both_forms(&doc);
}

/// The one a naive writer gets wrong. XML collapses whitespace, so spaces written literally
/// come back missing — `doc/odt-format.md` §3.3.
#[test]
fn runs_of_spaces_survive_because_they_are_re_encoded() {
    for spelling in [
        "a    b",
        "  leading",
        "trailing  ",
        "  ",
        "a b c",
        "one  two   three",
        " ",
    ] {
        let doc = build(vec![(BlockKind::Paragraph, vec![text(spelling)])]);
        let back = roundtrip(&doc, Form::Flat);
        assert_eq!(
            back.blocks[0].text(),
            spelling,
            "{spelling:?} did not survive"
        );
    }
}

#[test]
fn a_nested_list_reconstructs_from_the_depths_the_model_flattened() {
    let doc = build(vec![
        (BlockKind::Paragraph, vec![text("before")]),
        (BlockKind::bullet(1), vec![text("one")]),
        (BlockKind::bullet(1), vec![text("two")]),
        (BlockKind::bullet(2), vec![text("two a")]),
        (BlockKind::bullet(2), vec![text("two b")]),
        (BlockKind::bullet(1), vec![text("three")]),
        (BlockKind::Paragraph, vec![text("after")]),
    ]);
    both_forms(&doc);
}

/// A jump of two levels at once has to open two elements, not one malformed one.
#[test]
fn a_list_that_jumps_two_levels_still_nests_properly() {
    let doc = build(vec![
        (BlockKind::bullet(1), vec![text("one")]),
        (BlockKind::bullet(3), vec![text("deep")]),
        (BlockKind::bullet(1), vec![text("back")]),
    ]);
    both_forms(&doc);
}

/// A document ending inside a list must still close every element it opened.
#[test]
fn a_document_ending_in_a_list_is_still_well_formed() {
    let doc = build(vec![
        (BlockKind::Paragraph, vec![text("intro")]),
        (BlockKind::bullet(2), vec![text("last")]),
    ]);
    both_forms(&doc);
}

/// A tab or a newline *inside a run's text* is significant whitespace and must become ODF's
/// element for it, as a run of spaces does — `grind text set` produces such text, and written
/// literally LibreOffice hands it back as a space (loop C's find).
#[test]
fn tabs_and_newlines_inside_a_run_survive_as_elements() {
    for (spelling, want) in [
        ("a\tb", "a\tb"),
        ("a\nb", "a\nb"),
        ("\ttab first", "\ttab first"),
        ("trailing tab\t", "trailing tab\t"),
        ("a\t  spaced after a tab", "a\t  spaced after a tab"),
        ("two\n\nbreaks", "two\n\nbreaks"),
        // XML normalises both line endings to `\n` before a reader ever sees them
        // (XML 1.0 §2.11), so this is what a reader gets whatever we write.
        ("crlf\r\nhere", "crlf\nhere"),
        ("cr\rhere", "cr\nhere"),
    ] {
        let doc = build(vec![(BlockKind::Paragraph, vec![text(spelling)])]);
        let bytes = odf::write(&doc, Form::Flat).expect("writes");
        let back = odf::read(&bytes).expect("reads back");
        assert_eq!(
            back.blocks[0].text(),
            want,
            "{spelling:?} did not survive\n--- wrote ---\n{}",
            String::from_utf8_lossy(&bytes)
        );
    }
}

#[test]
fn tabs_breaks_bookmarks_and_links_survive() {
    let doc = build(vec![(
        BlockKind::Paragraph,
        vec![
            Run::Bookmark {
                name: "start".to_owned(),
            },
            text("see "),
            Run::Text {
                text: "the docs".to_owned(),
                style: None,
                props: CharStyle::default(),
                href: Some("https://example.invalid/a?b=1&c=2".to_owned()),
            },
            Run::Tab,
            Run::Break,
            Run::Text {
                text: "emphasised".to_owned(),
                style: Some("Emph".to_owned()),
                props: CharStyle::default(),
                href: None,
            },
        ],
    )]);
    let back = roundtrip(&doc, Form::Flat);
    assert_eq!(back.bookmarks.len(), 1, "the anchor came back");
    let hrefs: Vec<_> = back.blocks[0]
        .runs
        .iter()
        .filter_map(|r| match r {
            Run::Text { href: Some(h), .. } => Some(h.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        hrefs,
        vec!["https://example.invalid/a?b=1&c=2"],
        "an ampersand in a URL is escaped once, not twice"
    );
}

#[test]
fn markup_characters_in_text_are_escaped_rather_than_emitted() {
    let doc = build(vec![(
        BlockKind::Paragraph,
        vec![text("a < b & c > d \"quoted\" 'single'")],
    )]);
    let back = roundtrip(&doc, Form::Flat);
    assert_eq!(back.blocks[0].text(), "a < b & c > d \"quoted\" 'single'");
}

/// R3: nothing written that the document does not use.
#[test]
fn the_output_carries_only_the_boilerplate_it_needs() {
    let plain = build(vec![(BlockKind::Paragraph, vec![text("hi")])]);
    let bytes = odf::write(&plain, Form::Flat).expect("writes");
    let xml = String::from_utf8(bytes).expect("utf-8");
    assert!(
        !xml.contains("xmlns:xlink"),
        "a document with no link declares no xlink namespace:\n{xml}"
    );
    assert!(
        xml.lines().count() < 12,
        "a one-paragraph document should be a handful of lines, not a template:\n{xml}"
    );

    let linked = build(vec![(
        BlockKind::Paragraph,
        vec![Run::Text {
            text: "x".to_owned(),
            style: None,
            props: CharStyle::default(),
            href: Some("https://x/".to_owned()),
        }],
    )]);
    let xml = String::from_utf8(odf::write(&linked, Form::Flat).expect("writes")).expect("utf-8");
    assert!(
        xml.contains("xmlns:xlink"),
        "and a document with one does:\n{xml}"
    );
}

/// The package form has to be a package: `mimetype` first, stored, byte-exact (§1.1).
#[test]
fn the_package_form_is_sniffable_as_a_text_document() {
    let doc = build(vec![(BlockKind::Paragraph, vec![text("hi")])]);
    let bytes = odf::write(&doc, Form::Package).expect("writes");
    assert_eq!(
        grind_text::kind(&bytes),
        Some(grind_text::DocumentKind::Text),
        "a reader must be able to tell what this is before parsing it"
    );
    // Only the flat form's root says it as well; the schema has no such attribute on a part's.
    let part = grind_core::odf::package::part(&bytes, "content.xml").expect("a content part");
    let flat = odf::write(&doc, Form::Flat).expect("writes");
    for (xml, says) in [(part, false), (flat, true)] {
        let xml = String::from_utf8(xml).expect("utf-8");
        assert_eq!(xml.contains("office:mimetype="), says, "{xml}");
    }
}

/// Writing does not change the document — the property every "save" depends on.
#[test]
fn writing_twice_produces_the_same_bytes() {
    let doc = build(vec![
        (BlockKind::Heading { level: 2 }, vec![text("H")]),
        (BlockKind::bullet(1), vec![text("a  b")]),
    ]);
    let once = odf::write(&doc, Form::Flat).expect("writes");
    let twice = odf::write(&doc, Form::Flat).expect("writes");
    assert_eq!(once, twice);

    // And reading-then-writing is stable: the second generation equals the first.
    let back = odf::read(&once).expect("reads");
    let again = odf::write(&back, Form::Flat).expect("writes");
    assert_eq!(
        String::from_utf8_lossy(&once),
        String::from_utf8_lossy(&again),
        "a document that has been through the reader writes identically"
    );
}

// --- Loop C proper: ours -> LibreOffice -> ours -------------------------------------------

const DEFAULT_CHECKOUT: &str = "/home/florian/code/github.com/LibreOffice/core";

/// Writer's test data, under the checkout root. `GRIND_LO_CORPUS` names the **root**, because
/// one clone serves both applications — Calc's corpus is at `sc/qa/unit/data`.
const CORPUS: &str = "sw/qa";

/// How many corpus documents the "back" direction takes. Each `soffice` conversion costs
/// seconds; loop A already reads all 1763, and what is under test here is the writer, which
/// does not vary per file.
const SAMPLE: usize = 20;

/// Skip corpus documents longer than this. A block-by-block comparison over a thousand-page
/// document is not a better test, only a slower one.
const MAX_COMPARED_BLOCKS: usize = 2_000;

/// A scratch directory that cleans itself up.
struct Lab {
    dir: PathBuf,
}

impl Lab {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("text-loop-c-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("in")).unwrap();
        std::fs::create_dir_all(dir.join("out")).unwrap();
        Self { dir }
    }

    fn input(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.dir.join("in").join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    /// Convert every staged input to flat XML in **one** soffice invocation.
    ///
    /// One invocation because startup dominates: a couple of seconds each time, against
    /// milliseconds per document once it is up. The private `UserInstallation` profile is not
    /// optional — without it this fights the developer's own running LibreOffice for the
    /// profile lock and either blocks or silently does nothing.
    fn convert(&self, inputs: &[PathBuf]) -> PathBuf {
        let out = self.dir.join("out");
        let status = self.try_convert(inputs);
        assert!(status.success(), "soffice exited with {status}");
        out
    }

    fn try_convert(&self, inputs: &[PathBuf]) -> std::process::ExitStatus {
        Command::new("soffice")
            .arg("--headless")
            .arg(format!(
                "-env:UserInstallation=file://{}",
                self.dir.join("profile").display()
            ))
            .args(["--convert-to", "fodt", "--outdir"])
            .arg(self.dir.join("out"))
            .args(inputs)
            .status()
            .expect("soffice failed to start")
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn have_soffice() -> bool {
    Command::new("soffice")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Is there a `soffice` on `PATH`, and can it handle *text* documents?
///
/// The second half is not paranoia, and it earned its place: the image this project pinned
/// when these tests were written was **Calc-only**. Its `share/registry/` held `calc.xcd` and
/// no `writer.xcd`, so it imported a `.fodt` as a *spreadsheet* and had no `fodt` export filter
/// to convert one back with, and every test below failed for a reason that had nothing to do
/// with this code. The pin was rebuilt with Writer in it and now converts all of them, so this
/// probe reports ready in CI and the tests gate — exactly the transition detecting the
/// capability was meant to make, with no line of this file changed to make it.
///
/// It stays because a developer's own `soffice` is not the pin: a `libreoffice-calc` package
/// with no `libreoffice-writer` beside it is a normal thing to have installed, and the honest
/// answer there is a notice rather than a failure.
///
/// Probed by *doing* the thing rather than by inspecting the install, because "which filters
/// are registered" is a question about a LibreOffice build's internals and "did it convert my
/// document" is the question the tests actually depend on.
fn oracle_ready(what: &str) -> bool {
    static PROBE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let ready = *PROBE.get_or_init(|| {
        if !have_soffice() {
            return false;
        }
        let lab = Lab::new("probe");
        let doc = build(vec![(BlockKind::Paragraph, vec![text("probe")])]);
        let path = lab.input("probe.fodt", &odf::write(&doc, Form::Flat).expect("writes"));
        lab.try_convert(std::slice::from_ref(&path));
        lab.dir.join("out/probe.fodt").exists()
    });
    if !ready {
        eprintln!(
            "skipping loop C (text, {what}): no soffice on PATH, or one with no Writer in it. \
             The pinned oracle (ci/libreoffice-image) has both — scripts/soffice-tests.sh runs \
             against it"
        );
    }
    ready
}

/// Read back what LO produced for one staged input, by name.
fn converted(out: &Path, input: &Path) -> Document {
    let name = input.file_stem().unwrap().to_str().unwrap();
    let path = out.join(format!("{name}.fodt"));
    assert!(
        path.exists(),
        "LibreOffice produced no output for {}: it could not open what we wrote",
        input.display()
    );
    grind_text::read_file(&path).unwrap_or_else(|e| panic!("re-reading {}: {e}", path.display()))
}

/// What came back, with LibreOffice's two structural additions allowed for.
///
/// **A Writer document cannot be empty**, and **it cannot end with a table.** Its model has no
/// body without a paragraph in it, and a table at the very end of one gets a paragraph after it
/// so there is somewhere to put the cursor. Both are measured rather than assumed —
/// `a_document_with_no_blocks_comes_back_holding_one` and
/// `a_document_ending_with_a_table_comes_back_with_a_paragraph_after_it` are the tests that pin
/// them, so either allowance goes red if LibreOffice stops doing it.
///
/// Deliberately narrow, both of them: the first fires only for a document that had *no* blocks,
/// the second only for one whose last block is in a table and which came back with exactly one
/// more block than it went in with. A real document that loses or gains a trailing paragraph
/// anywhere else still fails.
fn allowing_libreoffices_paragraph<'a>(want: &Document, got: &'a Document) -> &'a [Block] {
    let empty_gained_one = want.blocks.is_empty()
        && got.blocks.len() == 1
        && got.blocks[0].kind == BlockKind::Paragraph
        && got.blocks[0].is_empty();
    if empty_gained_one {
        return &[];
    }
    let ended_with_a_table = want.blocks.last().is_some_and(|b| b.cell.is_some())
        && got.blocks.len() == want.blocks.len() + 1
        && got
            .blocks
            .last()
            .is_some_and(|b| b.cell.is_none() && b.kind == BlockKind::Paragraph && b.is_empty());
    if ended_with_a_table {
        &got.blocks[..got.blocks.len() - 1]
    } else {
        &got.blocks
    }
}

/// Whether a comparison holds the two documents to the same *formatting*, or only to the same
/// structure and text. The two directions of loop C differ here, and the difference is
/// **measured** ([`a_character_style_over_a_whole_paragraph_is_hoisted_into_it`]):
///
/// * **out**, [`Styling::Compared`]: we build the document, with exactly the automatic styles the
///   writer emitted. Every property must survive LibreOffice.
/// * **back**, [`Styling::Ignored`]: the document handed to LibreOffice was *regenerated*, so its
///   `office:styles` is gone, and LibreOffice reorganises the rest — hoisting a character style
///   covering a whole paragraph into the paragraph's own automatic style, where a run-level
///   comparison does not see it. Style **names** are not compared in either direction, for the
///   same reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Styling {
    Compared,
    /// Compared, but a block all in one formatting may come back with none on its runs: the
    /// hoisting above, in documents that have such paragraphs.
    Hoisted,
    Ignored,
}

/// Where two blocks' **direct character formatting** differs, character by character.
///
/// Compared per character rather than per run because a run is a serialisation detail:
/// LibreOffice is free to split `bold` into two spans or merge two adjacent identical ones, and
/// neither changes what the document says. What must survive is *which characters are bold*.
///
/// Unlike a style **name**, this is compared strictly and is not part of the loop's documented
/// loosening. That is the whole point of resolving automatic styles into properties: a name has
/// nowhere to resolve in a regenerated document and formatting does not need one.
fn formatting_differences(want: &Block, got: &Block) -> Vec<String> {
    let (w, g) = (per_character(want), per_character(got));
    for (at, (w, g)) in w.iter().zip(&g).enumerate() {
        if w != g {
            return vec![format!("character {at} was {w:?}, back as {g:?}")];
        }
    }
    Vec::new()
}

/// One block's formatting, one entry per character it contains.
fn per_character(block: &Block) -> Vec<CharStyle> {
    block
        .runs
        .iter()
        .flat_map(|run| {
            let props = run.props().cloned().unwrap_or_default();
            std::iter::repeat_n(props, run.len())
        })
        .collect()
}

/// Every way two documents differ, as sentences. Not `assert_eq!` on the whole document: the
/// interesting output is *which block* moved, and a `Debug` dump of two hundred paragraphs is
/// not something anyone reads.
///
/// Structure and text, compared exactly. **Style names are not compared**, and that is this
/// loop's one documented loosening — see
/// [`a_style_name_the_document_does_not_declare_does_not_survive`] for the measurement behind
/// it and the test that keeps it honest.
fn differences(label: &str, want: &Document, got: &Document, styling: Styling) -> Vec<String> {
    let mut out = Vec::new();
    let got_blocks = allowing_libreoffices_paragraph(want, got);

    if want.blocks.len() != got_blocks.len() {
        out.push(format!(
            "{label}: {} blocks in, {} out",
            want.blocks.len(),
            got_blocks.len()
        ));
    }
    for (i, (w, g)) in want.blocks.iter().zip(got_blocks).enumerate() {
        if w.kind != g.kind {
            out.push(format!(
                "{label}: block {i} was {:?}, back as {:?}",
                w.kind, g.kind
            ));
        }
        if w.text() != g.text() {
            out.push(format!(
                "{label}: block {i} said {:?}, back as {:?}",
                w.text(),
                g.text()
            ));
        }
        // Where the block sits in a table, if it is in one. Compared whole — the table's name
        // included, because LibreOffice keeps `table:name` verbatim (`doc/odt-format.md` §5b)
        // and a table that came back under another name would be one this model had split.
        if w.cell != g.cell {
            out.push(format!(
                "{label}: block {i} was in {:?}, back in {:?}",
                w.cell, g.cell
            ));
        }
        let formatting = per_character(w);
        let hoisted = styling == Styling::Hoisted
            && formatting.windows(2).all(|pair| pair[0] == pair[1])
            && per_character(g).iter().all(CharStyle::is_plain);
        if styling != Styling::Ignored && !hoisted {
            for line in formatting_differences(w, g) {
                out.push(format!("{label}: block {i} {line}"));
            }
        }
        if out.len() > 20 {
            out.push(format!("{label}: ... and more"));
            return out;
        }
    }
    // A bookmark is `loc.rs`'s stable address, so losing one silently breaks every script that
    // used `#name`. Compared as the set of names: which block holds one is already covered by
    // the block comparison above, and the ids are minted fresh by each read.
    let (w, g): (Vec<_>, Vec<_>) = (
        want.bookmarks.keys().collect(),
        got.bookmarks.keys().collect(),
    );
    if w != g {
        out.push(format!("{label}: bookmarks {w:?}, back as {g:?}"));
    }
    out
}

/// The documents pushed through LibreOffice, one per thing the writer has to get right.
///
/// Shared with [`every_case_survives_our_own_round_trip`], so a case added here is checked both
/// ways round without being written twice.
fn cases() -> Vec<(String, Document)> {
    let mut all = vec![
        // The degenerate document. Legal, and the shape most likely to be written as something
        // LibreOffice rejects outright.
        ("empty".to_owned(), Document::empty()),
        (
            "headings".to_owned(),
            build(vec![
                (BlockKind::Heading { level: 1 }, vec![text("One")]),
                (BlockKind::Paragraph, vec![text("under one")]),
                (BlockKind::Heading { level: 2 }, vec![text("One point one")]),
                (
                    BlockKind::Heading { level: 6 },
                    vec![text("As deep as we author")],
                ),
                // Read at any level (rng:6867). Authoring stops at 6, but a document that
                // arrived with a level-9 heading has to leave with one.
                (
                    BlockKind::Heading { level: 9 },
                    vec![text("Deeper than that")],
                ),
                (BlockKind::Heading { level: 1 }, vec![text("Two")]),
            ]),
        ),
        // The whole reason `characters()` exists: every one of these comes back as a single
        // space if the writer emits the whitespace literally.
        (
            "whitespace".to_owned(),
            build(vec![
                (BlockKind::Paragraph, vec![text("  leading")]),
                (BlockKind::Paragraph, vec![text("trailing  ")]),
                (BlockKind::Paragraph, vec![text("inner    spaces")]),
                (BlockKind::Paragraph, vec![text("one  two   three")]),
                (BlockKind::Paragraph, vec![text(" ")]),
                (BlockKind::Paragraph, vec![text("a\tb")]),
                (BlockKind::Paragraph, vec![text("a\nb")]),
                (BlockKind::Paragraph, vec![text("a\t  after a tab")]),
                // An empty paragraph is a real thing — it is how a document spaces itself.
                (BlockKind::Paragraph, vec![]),
                (BlockKind::Paragraph, vec![text("after the empty one")]),
            ]),
        ),
        (
            "text".to_owned(),
            build(vec![
                (BlockKind::Paragraph, vec![text("plain")]),
                (
                    BlockKind::Paragraph,
                    vec![text("<tag> & \"quoted\" 'single'")],
                ),
                (BlockKind::Paragraph, vec![text("Grüße — ünïcodé ✓ 𝄞")]),
                // Text that looks like markup but is not, and the one entity a naive writer
                // escapes twice.
                (
                    BlockKind::Paragraph,
                    vec![text("&amp; is not an ampersand")],
                ),
            ]),
        ),
        // **Tables.** The second axis of the flat sequence (`crate::model::Cell`), and every
        // shape the writer has to fold back: several paragraphs in one cell, a cell holding a
        // heading rather than a paragraph, an empty cell, and a merged one with the covered
        // position beside it. It ends with a paragraph on purpose — a Writer document cannot
        // *end* with a table, and LibreOffice appends one when it does (`doc/odt-format.md`
        // §5b), which is a measurement rather than something to work around here.
        (
            "tables".to_owned(),
            build_cells(vec![
                (BlockKind::Paragraph, None, vec![text("before the table")]),
                cell("Prices", 0, 0, "Item"),
                cell("Prices", 0, 1, "Qty"),
                (
                    BlockKind::Heading { level: 3 },
                    Some(Cell::new("Prices", 0, 2)),
                    vec![text("Price")],
                ),
                cell("Prices", 1, 0, "Oak"),
                // Two blocks in one cell: `table-table-cell-content` is the body's own
                // production (rng:16126), so a cell holds as many blocks as it likes.
                cell("Prices", 1, 0, "second paragraph"),
                cell("Prices", 1, 1, "2"),
                // An empty cell — one block with nothing in it, which is what a cell always
                // has: `TableCell::end` materialises one for `<table:table-cell/>` because
                // LibreOffice does, so the two normalise alike and reading stays idempotent.
                (
                    BlockKind::Paragraph,
                    Some(Cell::new("Prices", 1, 2)),
                    vec![],
                ),
                (BlockKind::Paragraph, None, vec![text("between two tables")]),
                (
                    BlockKind::Paragraph,
                    Some(Cell {
                        table: "Merged".to_owned(),
                        row: 0,
                        column: 0,
                        columns_spanned: 2,
                        rows_spanned: 1,
                    }),
                    vec![text("spans two columns")],
                ),
                cell("Merged", 1, 0, "left"),
                cell("Merged", 1, 1, "right"),
                (BlockKind::Paragraph, None, vec![text("after the table")]),
            ]),
        ),
        (
            "lists".to_owned(),
            build(vec![
                (BlockKind::Paragraph, vec![text("before")]),
                (BlockKind::bullet(1), vec![text("one")]),
                (BlockKind::bullet(1), vec![text("two")]),
                (BlockKind::bullet(2), vec![text("two a")]),
                (BlockKind::bullet(2), vec![text("two b")]),
                (BlockKind::bullet(1), vec![text("three")]),
                (BlockKind::Paragraph, vec![text("after")]),
            ]),
        ),
        // Numbers beside bullets are two lists, at the first level and nested.
        (
            "lists-numbered".to_owned(),
            build(vec![
                (BlockKind::number(1), vec![text("first")]),
                (BlockKind::bullet(2), vec![text("dot")]),
                (BlockKind::number(2), vec![text("first a")]),
                (BlockKind::number(2), vec![text("first b")]),
                (BlockKind::number(1), vec![text("second")]),
                (BlockKind::bullet(1), vec![text("bullet")]),
                (BlockKind::number(1), vec![text("another first")]),
                (BlockKind::number(3), vec![text("deep")]),
            ]),
        ),
        // A jump of two levels has to open two elements, and a document ending inside a list
        // has to close everything it opened.
        (
            "lists-uneven".to_owned(),
            build(vec![
                (BlockKind::bullet(1), vec![text("one")]),
                (BlockKind::bullet(3), vec![text("deep")]),
                (BlockKind::bullet(1), vec![text("back")]),
                (BlockKind::bullet(2), vec![text("last, and unclosed")]),
            ]),
        ),
    ];

    // Direct character formatting, which has no name of its own in ODF: it is a generated
    // `style:style` in `office:automatic-styles` plus a `text:span` referring to it, and this
    // is the case that proves both halves of that reach LibreOffice and come back.
    all.push((
        "formatting".to_owned(),
        build(vec![
            (
                BlockKind::Paragraph,
                vec![
                    text("plain then "),
                    styled("bold", bold()),
                    text(" then "),
                    styled("italic", italic()),
                    text(" then plain again"),
                ],
            ),
            (
                BlockKind::Paragraph,
                vec![
                    // Every property at once, on one run, so a lost attribute is a named
                    // failure rather than a document that merely looks different. Small capitals
                    // stand apart: LibreOffice keeps one of them and `fo:text-transform`.
                    styled(
                        "everything",
                        CharStyle {
                            font_family: Some("Liberation Serif".to_owned()),
                            font_size: Some("14pt".to_owned()),
                            font_weight: Some("bold".to_owned()),
                            font_style: Some("italic".to_owned()),
                            underline: Some("solid".to_owned()),
                            line_through: Some("solid".to_owned()),
                            color: Some("#001f3f".to_owned()),
                            background: Some("#ffdc00".to_owned()),
                            letter_spacing: Some("0.1in".to_owned()),
                            letter_kerning: Some("false".to_owned()),
                            text_position: Some("super 58%".to_owned()),
                            font_variant: None,
                            text_transform: Some("uppercase".to_owned()),
                            origin: grind_text::style::Origin::default(),
                        },
                    ),
                    // The same formatting twice must pool into one declaration, and still be
                    // two runs with a plain one between them.
                    text(" and "),
                    styled("bold again", bold()),
                    text(" and "),
                    styled(
                        "Small",
                        CharStyle {
                            font_variant: Some("small-caps".to_owned()),
                            ..CharStyle::default()
                        },
                    ),
                ],
            ),
            (
                BlockKind::Heading { level: 1 },
                vec![text("a heading with "), styled("emphasis", italic())],
            ),
        ]),
    ));

    all.push((
        "inline".to_owned(),
        build(vec![
            (
                BlockKind::Paragraph,
                vec![
                    Run::Bookmark {
                        name: "intro".to_owned(),
                    },
                    text("see "),
                    Run::Text {
                        text: "the docs".to_owned(),
                        style: None,
                        // An ampersand in a URL is escaped once, not twice, and LibreOffice is
                        // the only judge of that which counts.
                        props: CharStyle::default(),
                        href: Some("https://example.invalid/a?b=1&c=2".to_owned()),
                    },
                    text(" then"),
                    Run::Tab,
                    text("tabbed"),
                    Run::Break,
                    text("and broken"),
                ],
            ),
            (
                BlockKind::Heading { level: 2 },
                vec![
                    Run::Bookmark {
                        name: "second anchor".to_owned(),
                    },
                    text("a bookmark on a heading"),
                ],
            ),
        ]),
    ));

    all
}

/// The local half, over the shared cases: our writer's output, read by our reader.
///
/// Green here and red in [`documents_we_write_survive_libreoffice`] is the interesting
/// combination — it means the writer is self-consistent and wrong.
#[test]
fn every_case_survives_our_own_round_trip() {
    for (name, doc) in cases() {
        for form in [Form::Flat, Form::Package] {
            let bytes = odf::write(&doc, form).unwrap_or_else(|e| panic!("{name}: {e}"));
            let back = odf::read(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
            let failures = differences(&name, &doc, &back, Styling::Compared);
            assert!(
                failures.is_empty(),
                "{name} ({form:?}): {failures:#?}\n--- wrote ---\n{}",
                String::from_utf8_lossy(&bytes)
            );
        }
    }
}

#[test]
fn documents_we_write_survive_libreoffice() {
    if !oracle_ready("out") {
        return;
    }

    let lab = Lab::new("out");
    let cases = cases();
    // Both physical forms, every case. They share a content writer but not a container, and the
    // container is where §1.1's byte-level rules live.
    let staged: Vec<_> = cases
        .iter()
        .flat_map(|(name, doc)| {
            [(Form::Flat, "fodt"), (Form::Package, "odt")].map(|(form, ext)| {
                let bytes = grind_text::write_bytes(doc, form).unwrap();
                // Distinct stems: LO names its output after the input's stem, so `x.odt` and
                // `x.fodt` would both convert onto `x.fodt`.
                let path = lab.input(&format!("{name}-{ext}.{ext}"), &bytes);
                (doc, path)
            })
        })
        .collect();

    let out = lab.convert(&staged.iter().map(|(_, p)| p.clone()).collect::<Vec<_>>());

    let mut failures = Vec::new();
    for (doc, path) in &staged {
        let label = path.file_name().unwrap().to_str().unwrap();
        failures.extend(differences(
            label,
            doc,
            &converted(&out, path),
            Styling::Compared,
        ));
    }

    for f in &failures {
        eprintln!("  {f}");
    }
    eprintln!("loop C (text, out): {} documents", staged.len());
    assert!(
        failures.is_empty(),
        "loop C (text, out): {} differences",
        failures.len()
    );
}

/// What each block wears in front of it: a list cut in two has the right blocks and the wrong
/// numbers.
fn marks(doc: &Document) -> Vec<Option<String>> {
    let app = grind_text::App::new();
    app.open_bytes("marks.fodt", &odf::write(doc, Form::Flat).expect("writes"))
        .expect("reads");
    app.get_viewport(0..doc.blocks.len())
        .iter()
        .map(|block| block.mark().map(str::to_owned))
        .collect()
}

/// Markdown saved as ODF: one of everything, and every Markdown file of this repository.
#[test]
fn markdown_documents_survive_libreoffice() {
    if !oracle_ready("markdown") {
        return;
    }
    let mut sources = vec![("everything".to_owned(), common::SAMPLE.to_owned())];
    sources.extend(common::markdown_files().into_iter().map(|path| {
        let text = std::fs::read_to_string(&path).unwrap();
        (path.display().to_string(), text)
    }));
    // Each part has a LibreOffice of its own, the long documents spread over them.
    const PARTS: usize = 4;
    sources.sort_by_key(|(_, text)| text.len());
    let failures: Vec<String> = std::thread::scope(|scope| {
        let parts: Vec<_> = (0..PARTS)
            .map(|part| {
                let sources = sources.iter().skip(part).step_by(PARTS);
                scope.spawn(move || through_libreoffice(part, sources))
            })
            .collect();
        parts
            .into_iter()
            .flat_map(|part| part.join().unwrap())
            .collect()
    });
    eprintln!("loop C (text, markdown): {} documents", sources.len());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// How each Markdown document differs once saved as ODF and converted.
fn through_libreoffice<'a>(
    part: usize,
    sources: impl Iterator<Item = &'a (String, String)>,
) -> Vec<String> {
    let lab = Lab::new(&format!("markdown-{part}"));
    let staged: Vec<_> = sources
        .enumerate()
        .map(|(n, (name, source))| {
            let doc = grind_text::commonmark::document(source, &grind_text::commonmark::nowhere);
            let bytes = grind_text::write_bytes(&doc, Form::Flat).unwrap();
            let want = odf::read(&bytes).unwrap();
            (name, want, lab.input(&format!("{n}.fodt"), &bytes))
        })
        .collect();
    let out = lab.convert(&staged.iter().map(|(.., p)| p.clone()).collect::<Vec<_>>());
    let mut failures = Vec::new();
    for (name, want, path) in &staged {
        let got = converted(&out, path);
        failures.extend(differences(name, want, &got, Styling::Hoisted));
        for (at, (w, g)) in marks(want).iter().zip(marks(&got)).enumerate() {
            if *w != g {
                failures.push(format!("{name}: block {at} wore {w:?}, back with {g:?}"));
            }
        }
    }
    failures
}

// --- The measured facts the comparison above is allowed to lean on ------------------------

/// **A Writer document cannot be empty.** The degenerate document comes back holding one empty
/// paragraph, which is why [`allowing_libreoffices_paragraph`] exists.
///
/// Its own test rather than a constant in a comment: the allowance is a hole in loop C, and a
/// hole that nothing checks is indistinguishable from a bug. If LibreOffice ever starts
/// preserving an empty body, this goes red and the allowance comes out.
#[test]
fn a_document_with_no_blocks_comes_back_holding_one() {
    if !oracle_ready("empty") {
        return;
    }
    let lab = Lab::new("empty");
    let bytes = grind_text::write_bytes(&Document::empty(), Form::Flat).expect("writes");
    let path = lab.input("empty.fodt", &bytes);
    let back = converted(&lab.convert(std::slice::from_ref(&path)), &path);

    assert_eq!(back.blocks.len(), 1, "one paragraph, not none and not two");
    assert_eq!(back.blocks[0].kind, BlockKind::Paragraph);
    assert!(back.blocks[0].is_empty(), "and nothing in it");
}

/// **A Writer document cannot end with a table**, which is the second half of the same rule:
/// there has to be somewhere to put the cursor after one, so LibreOffice appends an empty
/// paragraph. Measured here so that [`allowing_libreoffices_paragraph`]'s second allowance is a
/// recorded fact about the oracle rather than a convenience, and so it goes red the day the
/// oracle stops doing it.
///
/// `doc/odt-format.md` §5b records it beside the others.
#[test]
fn a_document_ending_with_a_table_comes_back_with_a_paragraph_after_it() {
    if !oracle_ready("trailing table") {
        return;
    }
    let lab = Lab::new("trailing-table");
    let doc = build_cells(vec![
        (BlockKind::Paragraph, None, vec![text("before")]),
        cell("Last", 0, 0, "in a cell"),
    ]);
    let bytes = grind_text::write_bytes(&doc, Form::Flat).expect("writes");
    let path = lab.input("trailing-table.fodt", &bytes);
    let back = converted(&lab.convert(std::slice::from_ref(&path)), &path);

    assert_eq!(back.blocks.len(), 3, "the two we wrote, and one more");
    assert_eq!(
        back.blocks[1].cell.as_ref().map(|c| c.table.as_str()),
        Some("Last"),
        "the table itself came back under its own name"
    );
    let last = back.blocks.last().expect("a last block");
    assert_eq!(last.kind, BlockKind::Paragraph);
    assert!(last.cell.is_none(), "and it is outside the table");
    assert!(last.is_empty(), "with nothing in it");
}

/// The rows a table repeats on every page come back as they were marked.
#[test]
fn heading_rows_survive_libreoffice() {
    if !oracle_ready("heading rows") {
        return;
    }
    let lab = Lab::new("heading-rows");
    let app = grind_text::App::new();
    app.insert_table(0, 4, 2, Some("Prices".to_owned()))
        .unwrap();
    app.set_header_rows(0, 2).unwrap();
    let path = lab.input("heading-rows.fodt", &app.save_bytes(Form::Flat).unwrap());
    let back = converted(&lab.convert(std::slice::from_ref(&path)), &path);
    assert_eq!(
        back.table_looks["Prices"].header_rows,
        std::collections::BTreeSet::from([0, 1])
    );
}

/// Cells merged across, down and both ways, and one split again, are what LibreOffice keeps.
#[test]
fn merged_cells_survive_libreoffice() {
    if !oracle_ready("merged cells") {
        return;
    }
    let lab = Lab::new("merged-cells");
    let texts = |rows: &[&str]| -> Vec<Vec<String>> {
        let row = |row: &&str| row.split(' ').map(str::to_owned).collect();
        rows.iter().map(row).collect()
    };
    let app = grind_text::App::new();
    let cells = texts(&["a b c d", "e f g h", "i j k l", "m n o p"]);
    app.insert_table_with(0, &cells, Some("Merged".to_owned()))
        .unwrap();
    let at = |text: &str| {
        let viewport = app.get_viewport(0..app.block_count());
        let found = viewport.iter().find(|block| block.text == text).unwrap();
        found.index
    };
    app.merge_cells(at("a"), at("b")).unwrap();
    app.merge_cells(at("h"), at("l")).unwrap();
    app.merge_cells(at("j"), at("o")).unwrap();
    app.merge_cells(at("c"), at("d")).unwrap();
    app.unmerge_cells(at("c")).unwrap();
    let path = lab.input("merged-cells.fodt", &app.save_bytes(Form::Flat).unwrap());
    let back = converted(&lab.convert(std::slice::from_ref(&path)), &path);
    let mine = grind_text::read_bytes("m.fodt", &app.save_bytes(Form::Flat).unwrap()).unwrap();
    let shape = |doc: &grind_text::Document| -> Vec<_> {
        let blocks = doc.blocks.iter().filter(|block| block.cell.is_some());
        blocks.map(|b| (b.text(), b.cell.clone())).collect()
    };
    assert_eq!(shape(&back), shape(&mine));
}

/// Rows and columns put in and taken out, through a merged cell and beside one, are what
/// LibreOffice keeps.
#[test]
fn rows_and_columns_that_came_and_went_survive_libreoffice() {
    use grind_text::table_look::Axis;
    if !oracle_ready("rows and columns of a table") {
        return;
    }
    let lab = Lab::new("table-lines");
    let app = grind_text::App::new();
    let row = |row: &str| row.split(' ').map(str::to_owned).collect();
    let cells: Vec<Vec<String>> = ["a b c d", "e f g h", "i j k l", "m n o p"]
        .map(row)
        .to_vec();
    app.insert_table_with(0, &cells, Some("Lines".to_owned()))
        .unwrap();
    let at = |text: &str| {
        let viewport = app.get_viewport(0..app.block_count());
        let found = viewport.iter().find(|block| block.text == text).unwrap();
        found.index
    };
    app.set_header_rows(0, 1).unwrap();
    app.merge_cells(at("f"), at("k")).unwrap();
    app.insert_table_lines(Axis::Rows, at("e"), at("e"), true)
        .unwrap();
    app.insert_table_lines(Axis::Columns, at("b"), at("c"), true)
        .unwrap();
    app.insert_table_lines(Axis::Rows, at("a"), at("a"), false)
        .unwrap();
    app.delete_table_lines(Axis::Rows, at("e"), at("e"))
        .unwrap();
    app.delete_table_lines(Axis::Columns, at("a"), at("a"))
        .unwrap();
    let path = lab.input("table-lines.fodt", &app.save_bytes(Form::Flat).unwrap());
    let back = converted(&lab.convert(std::slice::from_ref(&path)), &path);
    let mine = grind_text::read_bytes("m.fodt", &app.save_bytes(Form::Flat).unwrap()).unwrap();
    let shape = |doc: &grind_text::Document| -> Vec<_> {
        let blocks = doc.blocks.iter().filter(|block| block.cell.is_some());
        blocks.map(|b| (b.text(), b.cell.clone())).collect()
    };
    assert_eq!(shape(&back), shape(&mine));
    let (theirs, own) = (&back.table_looks["Lines"], &mine.table_looks["Lines"]);
    assert_eq!(theirs.header_rows, own.header_rows);
    assert!(grind_text::table_look::same_shares(
        &theirs.columns,
        &own.columns
    ));
}

/// Column widths set here are the ones LibreOffice draws and writes.
#[test]
fn column_widths_survive_libreoffice() {
    if !oracle_ready("column widths") {
        return;
    }
    let lab = Lab::new("column-widths");
    let app = grind_text::App::new();
    app.insert_table(0, 2, 3, Some("Prices".to_owned()))
        .unwrap();
    app.set_column_width(0, 0, 20.0).unwrap();
    let wanted = app.column_widths(0).unwrap();
    let path = lab.input("column-widths.fodt", &app.save_bytes(Form::Flat).unwrap());
    let back = converted(&lab.convert(std::slice::from_ref(&path)), &path);
    assert!(
        grind_text::table_look::same_shares(&back.table_looks["Prices"].columns, &wanted),
        "{:?}, not {wanted:?}",
        back.table_looks["Prices"].columns
    );
}

/// **A `text:style-name` written into a regenerated document does not survive, because the writer
/// declares no styles** — loop C's one loosening for text, and why [`differences`] compares
/// structure and text but not style names. Six cases, measured together because the contrast makes
/// the rule legible:
///
/// | What the document says | What comes back | |
/// |---|---|---|
/// | A name LibreOffice itself defines (`Quotations`) | `Quotations` | kept |
/// | `office:styles`, with a property | `NamedWith` | kept |
/// | `office:styles`, with no properties at all | `NamedBare` | kept |
/// | `office:automatic-styles`, with a property | **`P1`** | formatting kept, *name* renumbered |
/// | `office:automatic-styles`, with no properties | `Standard` | dropped |
/// | Declared nowhere | `Standard` | dropped |
///
/// ODF's own distinction, applied exactly: a **named** style is an identity and keeps its name; an
/// **automatic** one is anonymous direct formatting, renumbered into LibreOffice's sequence; a
/// name resolving to nothing goes.
///
/// The last row is the cost: the writer is minimal (R3), emits no `office:styles`, and the model
/// carries a style's name but not its properties, so `grind text style p1 --style Mine` on a
/// document authored from nothing means nothing to LibreOffice. A document *read from a file*
/// splices, keeping its own `office:styles`, so the gap is a new document's (`doc/text-core.md`).
/// The day the writer declares styles, the last row goes red and [`differences`] gains a style
/// comparison.
#[test]
fn a_style_name_this_build_wrote_does_not_survive() {
    if !oracle_ready("styles") {
        return;
    }
    // Hand-written rather than built through the writer, because the point is a document that
    // *does* declare its styles — which this writer cannot produce.
    const DECLARED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text">
 <office:styles>
  <style:style style:name="NamedWith" style:family="paragraph">
   <style:text-properties fo:font-weight="bold"/>
  </style:style>
  <style:style style:name="NamedBare" style:family="paragraph"/>
 </office:styles>
 <office:automatic-styles>
  <style:style style:name="AutoWith" style:family="paragraph">
   <style:text-properties fo:font-style="italic"/>
  </style:style>
  <style:style style:name="AutoBare" style:family="paragraph"/>
 </office:automatic-styles>
 <office:body>
  <office:text>
   <text:p text:style-name="Quotations">built in</text:p>
   <text:p text:style-name="NamedWith">named, with a property</text:p>
   <text:p text:style-name="NamedBare">named, with nothing in it</text:p>
   <text:p text:style-name="AutoWith">automatic, with a property</text:p>
   <text:p text:style-name="AutoBare">automatic, with nothing in it</text:p>
   <text:p text:style-name="NeverDeclared">not declared at all</text:p>
  </office:text>
 </office:body>
</office:document>
"#;

    let lab = Lab::new("styles");
    let path = lab.input("styles.fodt", DECLARED.as_bytes());
    let back = converted(&lab.convert(std::slice::from_ref(&path)), &path);

    let styles: Vec<_> = back.blocks.iter().map(|b| b.style.as_deref()).collect();
    assert_eq!(
        styles,
        vec![
            Some("Quotations"),
            Some("NamedWith"),
            Some("NamedBare"),
            // Renumbered, not dropped: the italic is still there, under LibreOffice's own name
            // for it. An automatic style is anonymous, so the name was never the identity.
            Some("P1"),
            // Nothing to keep, so nothing kept: `Standard` is LibreOffice's default paragraph
            // style, which is what a paragraph with no style of its own gets.
            Some("Standard"),
            Some("Standard"),
        ],
        "a named style keeps its name; an automatic one keeps only its formatting"
    );
    // And the text is untouched in every row — a dropped style loses formatting, never content.
    assert_eq!(
        back.blocks.iter().map(Block::text).collect::<Vec<_>>(),
        vec![
            "built in",
            "named, with a property",
            "named, with nothing in it",
            "automatic, with a property",
            "automatic, with nothing in it",
            "not declared at all",
        ]
    );
}

/// **A character style covering a whole paragraph is hoisted into the paragraph** — why the "back"
/// direction passes [`Styling::Ignored`], a fact about LibreOffice rather than a licence to stop
/// checking.
///
/// Two paragraphs, both in Cambria and nothing else: one span over all of the first, and a plain
/// word between two Cambria spans in the second. LibreOffice moves the first's font onto a
/// `style:family="paragraph"` automatic style with no `text:span`, and leaves the second's spans
/// where they were. The formatting is not lost — it moved to the paragraph's style, where a
/// run-level comparison does not see it. Most real paragraphs are uniform, so most hoist. When
/// runs carry their paragraph's style, this goes red and both directions compare formatting.
#[test]
fn a_character_style_over_a_whole_paragraph_is_hoisted_into_it() {
    if !oracle_ready("hoist") {
        return;
    }
    let font = CharStyle {
        font_family: Some("Cambria".to_owned()),
        ..CharStyle::default()
    };
    let doc = build(vec![
        (
            BlockKind::Paragraph,
            vec![styled("all of it is Cambria", font.clone())],
        ),
        (
            BlockKind::Paragraph,
            vec![
                styled("Cambria ", font.clone()),
                text("plain "),
                styled("Cambria", font),
            ],
        ),
    ]);

    let lab = Lab::new("hoist");
    let bytes = grind_text::write_bytes(&doc, Form::Flat).expect("writes");
    let path = lab.input("hoist.fodt", &bytes);
    let back = converted(&lab.convert(std::slice::from_ref(&path)), &path);

    assert_eq!(
        per_character(&back.blocks[0]),
        vec![CharStyle::default(); doc.blocks[0].len()],
        "a uniform paragraph came back with nothing on its runs — it went onto the paragraph"
    );
    assert_eq!(
        per_character(&back.blocks[1]),
        per_character(&doc.blocks[1]),
        "and a mixed one came back exactly as it went, which is what makes the first a hoist \
         rather than a loss"
    );
}

// --- direction "back": LibreOffice -> ours -> LibreOffice -> ours -------------------------

/// Corpus documents to push back out through the writer.
///
/// Longest first. Taking the alphabetically first twenty instead gives a sample of regression
/// fixtures — one-paragraph documents that reproduce one import bug each — and a few dozen
/// blocks to check the whole writer against.
fn sample(root: &Path) -> Vec<(PathBuf, Document)> {
    fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            // LibreOffice's own `fail/` directories hold documents it is *meant* to refuse —
            // fuzzer reproducers like `odt/fail/forcepoint-xstor-1.odt`, whose package it will
            // not open. A save now carries a package's entries as they were, so our copy is
            // exactly as unopenable as the original, and a differential needs an oracle that
            // can read the thing being compared. Loop A still reads every one of them.
            if path.is_dir() && path.file_name().is_some_and(|name| name == "fail") {
                continue;
            }
            if path.is_dir() {
                collect(&path, out);
            } else if matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("odt" | "fodt")
            ) {
                out.push(path);
            }
        }
    }

    let mut files = Vec::new();
    collect(root, &mut files);
    files.sort();

    let mut eligible: Vec<_> = files
        .iter()
        // Unreadable or encrypted: loop A owns that verdict, not this one.
        .filter_map(|path| Some((path.clone(), grind_text::read_file(path).ok()?)))
        .filter(|(_, doc)| !doc.blocks.is_empty() && doc.blocks.len() <= MAX_COMPARED_BLOCKS)
        .collect();
    eligible.sort_by(|a, b| b.1.blocks.len().cmp(&a.1.blocks.len()).then(a.0.cmp(&b.0)));
    eligible.truncate(SAMPLE);
    eligible.sort_by(|a, b| a.0.cmp(&b.0));
    eligible
}

#[test]
fn libreoffice_documents_survive_our_writer() {
    if !oracle_ready("back") {
        return;
    }
    let root = PathBuf::from(
        std::env::var("GRIND_LO_CORPUS").unwrap_or_else(|_| DEFAULT_CHECKOUT.to_owned()),
    )
    .join(CORPUS);
    if !root.is_dir() {
        eprintln!(
            "skipping loop C (text, back): no LibreOffice corpus at {}",
            root.display()
        );
        return;
    }

    let files = sample(&root);
    assert!(
        !files.is_empty(),
        "no documents found in {}",
        root.display()
    );

    let lab = Lab::new("back");
    let staged: Vec<_> = files
        .iter()
        .enumerate()
        .map(|(i, (path, doc))| {
            let bytes = grind_text::write_bytes(doc, Form::Package).unwrap();
            // Numbered: corpus stems are not unique across `sw/qa`'s many directories.
            let staged = lab.input(&format!("{i:03}.odt"), &bytes);
            // The original as well, untouched, for LibreOffice to round-trip on its own.
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("odt");
            let own = lab.input(&format!("{i:03}-own.{ext}"), &std::fs::read(path).unwrap());
            (path.clone(), doc, staged, own)
        })
        .collect();

    // A comparison finds nothing in a document that holds nothing, so the sample has to be
    // shown to have substance — otherwise a drifting filter turns this into twenty empty
    // documents agreeing with twenty empty documents, which passes forever.
    let blocks: usize = staged.iter().map(|(_, doc, _, _)| doc.blocks.len()).sum();
    eprintln!(
        "loop C (text, back): {} documents, {blocks} blocks",
        files.len()
    );
    assert!(
        blocks > 500,
        "sample holds only {blocks} blocks; it is not testing the writer"
    );

    let inputs: Vec<PathBuf> = staged
        .iter()
        .flat_map(|(_, _, ours, own)| [ours.clone(), own.clone()])
        .collect();
    let out = lab.convert(&inputs);

    let mut failures = Vec::new();
    for (original, doc, path, own) in &staged {
        let label = original.file_name().unwrap().to_str().unwrap();
        // What LibreOffice does to the original on its own is the oracle's behaviour, not a
        // fault in what we wrote: a save carries every block nobody edited as the file's own
        // bytes, so LibreOffice treats it exactly as it treats the original. A difference counts
        // only where its round-trip of the original does not show it too — the same rule as
        // the spreadsheet's loop C (back).
        let theirs = differences(label, doc, &converted(&out, own), Styling::Ignored);
        failures.extend(
            differences(label, doc, &converted(&out, path), Styling::Ignored)
                .into_iter()
                .filter(|difference| !theirs.contains(difference)),
        );
    }

    for f in failures.iter().take(30) {
        eprintln!("  {f}");
    }
    assert!(
        failures.is_empty(),
        "loop C (text, back): {} differences",
        failures.len()
    );
}

/// A footnote and an endnote edited with the body's actions — words typed, a paragraph split, a
/// word made bold — come back from LibreOffice as they were saved: class, mark, paragraphs, words
/// and formatting.
#[test]
fn edited_notes_survive_libreoffice() {
    if !oracle_ready("notes") {
        return;
    }
    const NOTES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:mimetype="application/vnd.oasis.opendocument.text" office:version="1.4">
  <office:body>
    <office:text>
      <text:p>Alpha<text:note text:id="ftn1" text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>First note.</text:p></text:note-body></text:note> beta.</text:p>
      <text:p>Gamma<text:note text:id="ftn2" text:note-class="endnote"><text:note-citation>i</text:note-citation><text:note-body><text:p>Second note.</text:p></text:note-body></text:note> delta.</text:p>
    </office:text>
  </office:body>
</office:document>"#;
    let caret = |block, offset| grind_text::Caret { block, offset };
    let app = grind_text::App::new();
    app.open_bytes("notes.fodt", NOTES.as_bytes()).unwrap();
    app.in_note(caret(0, 5), |note| {
        note.insert_text(caret(0, 6), "and only ")?;
        note.split_block(caret(0, 10))
    })
    .unwrap();
    app.in_note(caret(1, 5), |note| {
        note.set_char_style(caret(0, 0), caret(0, 6), &bold())
            .map(|_| ())
    })
    .unwrap();
    let notes = |app: &grind_text::App| -> Vec<(bool, String, Vec<String>)> {
        app.notes()
            .into_iter()
            .map(|(_, note)| {
                let text = note.paragraphs.iter().map(|p| p.text(1, 1)).collect();
                (note.endnote, note.citation, text)
            })
            .collect()
    };
    let want = notes(&app);
    assert_eq!(
        want,
        [
            (
                false,
                "1".into(),
                vec!["First and ".into(), "only note.".into()]
            ),
            (true, "i".into(), vec!["Second note.".into()])
        ]
    );
    let lab = Lab::new("notes");
    let path = lab.input("notes.fodt", &app.save_bytes(Form::Flat).unwrap());
    let out = lab.convert(std::slice::from_ref(&path));
    let back = grind_text::App::new();
    back.open_file(&out.join("notes.fodt")).unwrap();
    assert_eq!(notes(&back), want);
    let bold_back = back.notes()[1].1.paragraphs[0].looks[0]
        .props
        .font_weight
        .clone();
    assert_eq!(bold_back.as_deref(), Some("bold"));
}

/// Footnotes and endnotes grind inserts — into a new document that declares no styles, and among
/// notes LibreOffice wrote — come back from LibreOffice where they were cited, counted as grind
/// counted them, with their words and Writer's own paragraph style (`doc/odt-format.md` §5c
/// facts 92 and 94).
#[test]
fn inserted_notes_survive_libreoffice() {
    if !oracle_ready("inserted-notes") {
        return;
    }
    let caret = |block, offset| grind_text::Caret { block, offset };
    let app = grind_text::App::new();
    app.insert_text(caret(0, 0), "Cited here and there.")
        .unwrap();
    app.insert_note(caret(0, 10), false, "Second, typed first.")
        .unwrap();
    app.insert_note(caret(0, 5), false, "First.").unwrap();
    app.insert_note(caret(0, 22), true, "At the end.").unwrap();
    let notes =
        |app: &grind_text::App| -> Vec<(usize, usize, bool, String, String, Option<String>)> {
            app.notes()
                .into_iter()
                .map(|(at, note)| {
                    let paragraph = &note.paragraphs[0];
                    (
                        at.block,
                        at.offset,
                        note.endnote,
                        note.citation,
                        paragraph.text(1, 1),
                        paragraph.style.clone(),
                    )
                })
                .collect()
        };
    let want = notes(&app);
    assert_eq!(
        want.iter()
            .map(|n| (n.1, n.3.as_str(), n.5.as_deref()))
            .collect::<Vec<_>>(),
        [
            (5, "1", Some("Footnote")),
            (11, "2", Some("Footnote")),
            (22, "i", Some("Endnote"))
        ]
    );
    let lab = Lab::new("inserted-notes");
    let path = lab.input("inserted.fodt", &app.save_bytes(Form::Flat).unwrap());
    let out = lab.convert(std::slice::from_ref(&path));
    let back = grind_text::App::new();
    back.open_file(&out.join("inserted.fodt")).unwrap();
    assert_eq!(notes(&back), want);
}
