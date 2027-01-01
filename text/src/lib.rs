// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! ODF word processor core. **\[ODT\]**
//!
//! The `office:text` content model on top of `grind-core`'s packaging and tolerant reader.
//! `doc/odt-format.md` is the clean-room notes (its §5 is unverified and may not be
//! implemented) and `doc/text-core.md` the scope line, which [`implemented`] is checked
//! against by `tests/scope.rs`.
//!
//! Line layout is `grind_core::layout`'s (`doc/text-layout.md`): a shell supplies font metrics
//! through [`Metrics`], and through [`Faces`] which of them each block is set in. [`flow`]
//! stacks the laid-out blocks down a continuous page.
//!
//! A run carries **direct** formatting only ([`style`]): an automatic style is resolved onto
//! the run, a named style such as `Emphasis` stays a name.

#![warn(unreachable_pub)]

mod app;

// The document and what changes it.
mod action;
mod changes;
pub mod loc;
pub mod marginal;
mod merge;
pub mod model;
mod note;
pub mod numbering;
pub mod paragraph;
pub mod style;
pub mod table_look;

// In and out: ODF, Markdown, the projection, and lint.
pub mod commonmark;
pub mod diff;
pub mod lint;
pub mod odf;
pub mod projection;

// What every shell would otherwise work out for itself, decided here so that no two disagree.
pub mod blocks;
pub mod caret;
pub mod find;
pub mod flow;
pub mod format;
pub mod grammar;
pub mod inspect;
pub mod look;
pub mod markdown;
pub mod page;
pub mod paint;
pub mod picture;
#[cfg(test)]
mod properties;
mod spell;
pub mod table;
mod typography;
pub mod word;

pub use action::Action;
pub use grind_core::layout::{self, Fixed, Layout, Metrics};
pub use grind_core::{Clash, DocumentKind, Error, Form, Observer, Outcome, Result, Side, kind};
use grind_core::{tr, tr_n};
pub use loc::{Caret, Loc, Target};
pub use model::{
    Block, BlockId, BlockKind, Cell, Document, MAX_LIST_DEPTH, NAMED_STYLES, PageUsage,
    ParagraphDefaults, Run, indent_kind, named_style_for,
};
pub use spell::{Lexicon, Misspelling};
pub use style::CharStyle;

use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, RwLock};

/// Every element of the ODF text content model this crate understands.
///
/// `tests/scope.rs` holds it to `doc/text-core.md` in both directions, so an element cannot be
/// read without being in the scope line, nor listed there without being read.
#[must_use]
pub fn implemented() -> Vec<&'static str> {
    vec![
        // Block level
        "text:p",
        "text:h",
        "text:list",
        "text:list-item",
        // Inline
        "text:span",
        "text:s",
        "text:tab",
        "text:line-break",
        "text:a",
        "text:bookmark",
        "draw:frame",
        "text:note",
        // Tables: rows and cells are spelled as a spreadsheet's, because `table:table` is one of
        // `text-content`'s own alternatives (rng:16938).
        "table:table",
        "table:table-column",
        "table:table-header-rows",
        "table:table-row",
        "table:table-cell",
        "table:covered-table-cell",
    ]
}

/// Read a `.odt` (package), `.fodt` (flat) or `.grind` (projection) document from bytes, sniffing
/// the form; `name` is only a label.
pub fn read_bytes(_name: &str, bytes: &[u8]) -> Result<Document> {
    // The projection is recognised by its first line.
    if grind_core::projection::is_projection(bytes).is_some() {
        let text = std::str::from_utf8(bytes).map_err(|e| Error::Projection(e.to_string()))?;
        return projection::read(text);
    }
    odf::read(bytes)
}

pub fn read_file(path: &Path) -> Result<Document> {
    read_bytes(&path.display().to_string(), &std::fs::read(path)?)
}

/// [`App::meta`] of a document.
pub(crate) fn meta_of(doc: &Document) -> grind_core::odf::Meta {
    let read = doc
        .source
        .as_deref()
        .and_then(|source| {
            grind_core::odf::Meta::read(source.package.as_deref().unwrap_or(&source.bytes)).ok()
        })
        .unwrap_or_default();
    doc.meta.onto(read)
}

/// Serialise a document. See [`Form`].
pub fn write_bytes(doc: &Document, form: Form) -> Result<Vec<u8>> {
    let mut sized;
    let doc = if doc.markdown.is_some() && form != Form::Projection {
        sized = doc.clone();
        app::structure::size_pictures(&mut sized);
        &sized
    } else {
        doc
    };
    let bytes = odf::write(doc, form)?;
    if form == Form::Projection || doc.meta.is_empty() {
        return Ok(bytes);
    }
    doc.meta.apply(&bytes)
}

/// Write a document, choosing the form from the extension, `in_doubt` where it says nothing
/// ([`Form::for_saving`], `doc/flat-first.md`).
pub fn write_file(doc: &Document, path: &Path, in_doubt: Form) -> Result<()> {
    grind_core::atomic::write(path, &write_bytes(doc, Form::for_saving(path, in_doubt))?)?;
    Ok(())
}

/// Read a document, refusing one that is not a text document: the tolerant reader would hand a
/// spreadsheet back as an empty text document, so [`kind`](fn@kind) is checked first and the error
/// names the app that opens it.
///
/// A Markdown file — bytes that are not ODF, under a Markdown name — opens as a Markdown document
/// ([`commonmark::read`]), its pictures found through `resolve`.
pub fn open_bytes(name: &str, bytes: &[u8]) -> Result<Document> {
    open_with(name, bytes, &commonmark::nowhere)
}

fn open_with(name: &str, bytes: &[u8], resolve: &commonmark::Resolve<'_>) -> Result<Document> {
    match kind(bytes) {
        Some(DocumentKind::Text) => read_bytes(name, bytes),
        None if commonmark::is_markdown_name(name) => commonmark::read(bytes, resolve),
        other => Err(grind_core::Error::UnsupportedKind(other)),
    }
}

/// A window onto the document — what a renderer draws, and the only way a shell reads blocks. No
/// getter hands out the whole document, or a shell would keep its own copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Viewport {
    pub blocks: Range<usize>,
    items: Vec<BlockView>,
}

/// One block, as a reader sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockView {
    /// Where it is now. 0-based; `loc::format` is the only place this becomes a `p12`.
    pub index: usize,
    pub id: BlockId,
    pub kind: BlockKind,
    /// The named paragraph style, if any.
    pub style: Option<String>,
    /// The block's plain text.
    pub text: String,
    /// The block's content as runs of uniform formatting, in order — the pieces
    /// [`App::layout_block`] measures — carried here so text and formatting are read in one call.
    pub runs: Vec<RunView>,
    /// Whether anything about this block is directly formatted rather than inherited from its
    /// named style — what `grind text formatting` lists.
    pub styled: bool,
    /// The bookmarks anchored inside this block, as (character offset, name), in order
    /// (`doc/view-modes.md` §3.6). A bookmark contributes no characters, so this is what an
    /// overlay draws. Always filled: it costs a walk of the block's runs.
    pub marks: Vec<(usize, String)>,
    /// Whether this is an index's generated entry rather than the document's own text
    /// ([`Block::generated`]) — shown, not edited.
    pub generated: bool,
    /// Where this block sits in a table, if it is in one (`model::Cell`).
    pub cell: Option<model::Cell>,
    /// What a list item wears in front of it — `1.`, `2.a)`, the style's bullet — derived from its
    /// list's style and place (`numbering::labels`), never stored; a heading's number is
    /// [`BlockView::number`]. Empty for a list header or an item's second paragraph; `None` where
    /// the list states no style and a shell draws its own bullet ([`BlockView::mark`]).
    pub label: Option<String>,
    /// The list style the label comes from and the level in it ([`App::level_indent`]).
    pub(crate) list: Option<(String, u32)>,
}

impl BlockView {
    /// What to draw in front of this block: its list label, a shell's bullet for a list item whose
    /// list states no style, or nothing.
    #[must_use]
    pub fn mark(&self) -> Option<&str> {
        let BlockKind::ListItem { depth, .. } = self.kind else {
            return None;
        };
        match self.label.as_deref() {
            Some("") => None,
            Some(label) => Some(label),
            None => Some(paint::bullet(depth)),
        }
    }

    /// A heading's number from the outline style — `1`, `2.1.3` — or `None`.
    #[must_use]
    pub fn number(&self) -> Option<&str> {
        match self.kind {
            BlockKind::Heading { .. } => self.label.as_deref().filter(|label| !label.is_empty()),
            _ => None,
        }
    }

    /// A heading the outline leaves unnumbered (`text:is-list-header`), at its level's left margin
    /// with no label.
    #[must_use]
    pub fn unnumbered(&self) -> bool {
        matches!(self.kind, BlockKind::Heading { .. }) && self.label.as_deref() == Some("")
    }
}

/// One run of uniformly formatted characters, as a reader sees it. A tab and a line break are one
/// character each, so offsets here are [`Caret`] offsets, and a bookmark contributes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunView {
    /// Where this run starts, in characters from the beginning of the block.
    pub start: usize,
    /// Its characters. `\t` for a `text:tab` and `\n` for a `text:line-break`.
    pub text: String,
    /// The direct character formatting on it.
    pub props: CharStyle,
    /// What it looks like: its named character style's formatting down that style's chain, with
    /// [`RunView::props`] over it (`paragraph::shown`) — what a painter draws and a layout
    /// measures. `props` is what a toolbar reads and writes.
    pub shown: CharStyle,
    /// The named character style it carries ([`crate::style`]).
    pub style: Option<String>,
    /// `xlink:href`, when the run is inside a link.
    pub href: Option<String>,
    /// The image this run is — `Some` only for a [`Run::Image`] — for a shell that draws the
    /// picture rather than the placeholder character.
    ///
    /// ponytail: clones the bytes on every [`App::get_viewport`]; a cache keyed by identity, if a
    /// document with many large images ever needs it.
    pub image: Option<ImageView>,
}

impl RunView {
    /// One past its last character.
    #[must_use]
    pub fn end(&self) -> usize {
        self.start + self.text.chars().count()
    }
}

/// One embedded image, as a reader sees it — the data half of [`RunView::image`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageView {
    pub mime: String,
    pub data: Vec<u8>,
    /// `svg:width` / `svg:height`, ODF lengths kept verbatim (`"5cm"`), optional.
    pub width: Option<String>,
    pub height: Option<String>,
    /// Its alternative text, short and long (`svg:title`, `svg:desc`) — [`App::set_image_alt`].
    pub title: Option<String>,
    pub description: Option<String>,
    /// Where it floats, for a picture the file let the text run through.
    pub floating: Option<picture::Floating>,
    /// What its frame cuts from it.
    pub crop: Option<picture::Crop>,
    /// How it sits on its line, for a picture set as a character with no figure of its own;
    /// `None` for any other.
    pub seat: Option<picture::Seat>,
}

/// Whether a block is a picture, optionally followed by its caption's text — the shape
/// [`App::insert_image`] makes in an empty paragraph, and how an ODF frame-inside-a-frame reads
/// (`doc/odt-format.md`). A shell draws it as a picture; an image mid-sentence still draws as
/// `\u{fffc}` (`doc/text-shell.md`).
///
/// A caption may be several runs — a field numbers Writer's `Figure 3:` — and is the block's
/// text after the picture.
#[must_use]
pub fn picture_of(block: &BlockView) -> Option<(&ImageView, Option<&str>)> {
    if block
        .runs
        .iter()
        .any(|run| run.image.as_ref().is_some_and(|i| i.floating.is_some()))
    {
        // Its paragraph is laid out as the text it holds, the picture drawn over it.
        return None;
    }
    match block.runs.as_slice() {
        [run] => run.image.as_ref().map(|image| (image, None)),
        [run, rest @ ..] if rest.iter().all(|run| run.image.is_none()) => {
            let image = run.image.as_ref()?;
            let from = block
                .text
                .char_indices()
                .nth(rest[0].start)
                .map_or(block.text.len(), |(at, _)| at);
            Some((image, Some(&block.text[from..])))
        }
        _ => None,
    }
}

impl Viewport {
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&BlockView> {
        self.items.get(index.checked_sub(self.blocks.start)?)
    }

    pub fn iter(&self) -> impl Iterator<Item = &BlockView> {
        self.items.iter()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// One table, as a reader sees it — [`App::table`]'s answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    /// `table:name`, which is the table's identity in a flat sequence ([`model::Cell`]).
    pub name: String,
    /// The blocks it is made of: the maximal run of consecutive blocks naming it.
    pub blocks: Range<usize>,
    /// Counting every position a span covers, so a two-column table with a merged cell is still
    /// two columns wide.
    pub rows: u32,
    pub columns: u32,
    /// How many rows from the top are heading rows, repeated on every page it goes on over.
    pub header_rows: u32,
}

/// One heading, as the outline lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    pub index: usize,
    pub level: u32,
    /// The outline path — `[2, 1, 3]` for §2.1.3 — computed, since the document stores no outline
    /// (`doc/odt-format.md` §2).
    pub path: Vec<u32>,
    pub text: String,
}

impl Heading {
    /// The address a user can type back — `§2.1.3`, which survives edits elsewhere where `p12`
    /// would not.
    #[must_use]
    pub fn address(&self) -> String {
        loc::format_outline(&self.path)
    }
}

/// One search hit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub index: usize,
    /// Character offset within the block, so the address is `p12+40`.
    pub offset: usize,
    /// In a footnote or endnote, the place in its text; `index` and `offset` are then its mark's.
    pub note: Option<Caret>,
    /// The line the hit is on, for context.
    pub text: String,
}

impl Match {
    /// `p12+40`, or `p12+40/p1+3` for character 3 of the first paragraph of the note marked there.
    #[must_use]
    pub fn address(&self) -> String {
        let at = loc::format_offset(self.index, self.offset);
        match self.note {
            Some(place) => format!("{at}/{}", loc::format_offset(place.block, place.offset)),
            None => at,
        }
    }
}

/// Every hit `starts` finds, as character offsets, in the body and in its notes, in document
/// order: a note's after its paragraph's hits up to its mark.
fn hits_in(doc: &Document, starts: impl Fn(&str) -> Vec<usize>) -> Vec<Match> {
    let mut hits = Vec::new();
    for (index, block) in doc.blocks.iter().enumerate() {
        let text = block.text();
        for offset in starts(&text) {
            hits.push(Match {
                index,
                offset,
                note: None,
                text: text.clone(),
            });
        }
    }
    for (mark, paragraphs) in note::read(doc) {
        for (paragraph, block) in paragraphs.iter().enumerate() {
            let text = block.text();
            for offset in starts(&text) {
                hits.push(Match {
                    index: mark.block,
                    offset: mark.offset,
                    note: Some(Caret {
                        block: paragraph,
                        offset,
                    }),
                    text: text.clone(),
                });
            }
        }
    }
    hits.sort_by_key(|hit| (hit.index, hit.offset, hit.note.is_some()));
    hits
}

/// The names a new table cannot have. One deleted since is among them: it would hand its look
/// and its styles to a new one of its name.
fn table_names(doc: &Document) -> std::collections::BTreeSet<String> {
    let cells = doc.blocks.iter().filter_map(|block| block.cell.as_ref());
    cells
        .map(|cell| &cell.table)
        .chain(doc.table_looks.keys())
        .cloned()
        .collect()
}

/// A `table:name` that is not `taken`: `Table1`, `Table2`, …, as LibreOffice names them. A table
/// is the run of blocks naming it, so two adjacent tables sharing a name would be one.
fn unused_table_name(taken: &std::collections::BTreeSet<String>) -> String {
    (1..=u32::MAX)
        .map(|n| format!("Table{n}"))
        .find(|name| !taken.contains(name))
        .unwrap_or_else(|| "Table".to_owned())
}

/// What `words` counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub words: usize,
    pub characters: usize,
    pub blocks: usize,
    pub headings: usize,
}

impl Counts {
    /// One block's, with the words and characters of the notes it cites, as Writer counts them
    /// (`doc/odt-format.md` §5c fact 93).
    fn of(block: &Block) -> Counts {
        let mut counts = Counts::part(block, 0..usize::MAX);
        for run in &block.runs {
            if let Run::Note(note) = run {
                for paragraph in note.read() {
                    let more = Counts::part(&paragraph, 0..usize::MAX);
                    counts.words += more.words;
                    counts.characters += more.characters;
                }
            }
        }
        counts
    }

    /// The characters `chars` of one block, by character offset.
    fn part(block: &Block, chars: Range<usize>) -> Counts {
        let mut counts = Counts {
            blocks: 1,
            headings: usize::from(block.outline_level().is_some()),
            ..Counts::default()
        };
        let mut in_word = false;
        let all = block.runs.iter().flat_map(|run| run.text().chars());
        for c in all.skip(chars.start).take(chars.len()) {
            counts.characters += 1;
            counts.words += usize::from(!in_word && !c.is_whitespace());
            in_word = !c.is_whitespace();
        }
        counts
    }

    fn add(self, other: Counts) -> Counts {
        Counts {
            words: self.words + other.words,
            characters: self.characters + other.characters,
            blocks: self.blocks + other.blocks,
            headings: self.headings + other.headings,
        }
    }

    /// How long the document is, in parts a client joins: its words, then how long they take to
    /// read when there are any.
    #[must_use]
    pub fn length(&self) -> Vec<String> {
        let mut parts = vec![tr_n!("{count} word", "{count} words", self.words)];
        if self.words > 0 {
            parts.push(tr!("{minutes} min read", minutes = self.reading_minutes()));
        }
        parts
    }

    /// The counts of a selection: its words, or its characters when it holds none; nothing for
    /// an empty one.
    #[must_use]
    pub fn selected(&self) -> Option<String> {
        match (self.words, self.characters) {
            (_, 0) => None,
            (0, n) => Some(tr_n!(
                "{count} character selected",
                "{count} characters selected",
                n
            )),
            (n, _) => Some(tr_n!("{count} word selected", "{count} words selected", n)),
        }
    }

    /// How many minutes the document takes to read, rounded up, at 230 words a minute.
    #[must_use]
    pub fn reading_minutes(&self) -> usize {
        self.words.div_ceil(230)
    }
}

/// Which measure and which [`Metrics`] each block is set in, asked per block as a caret motion
/// reaches it — Down-arrow out of a heading lands in a block set in a different face.
///
/// Called while [`App`] holds its read lock, so an implementation must not call back into it;
/// that is why it is given the block's kind and style name rather than the block.
pub trait Faces {
    /// The measure and the metrics for the block at `index`. `width` is in the provider's unit;
    /// zero or less means do not wrap, as for [`App::layout_block`].
    fn of(&self, index: usize, kind: &BlockKind, style: Option<&str>) -> (f32, &dyn Metrics);

    /// The space above and below the block at `index` when its paragraph style decides it — added
    /// to its neighbours', and above the first block too (`flow::Flow::push_spaced`). `None`,
    /// the default, is a screen's own spacing; a printed page answers from the styles.
    fn spacing(&self, _index: usize) -> Option<flow::Space> {
        None
    }

    /// What the block at `index`'s style says about page breaks around it ([`page::Breaks`]).
    /// `None` leaves the paginator's rules: a heading keeps with what follows.
    fn breaks(&self, _index: usize) -> Option<page::Breaks> {
        None
    }

    /// How the block's paragraph style sets its lines, in the face's unit: the first line's
    /// indent (`fo:text-indent`), where its tab characters go (`style:tab-stops`,
    /// `doc/odt-format.md` §5c fact 13) and its alignment (`fo:text-align`). The default is a
    /// plain screen's: no indent, a tab as wide as the metrics make it, every line at the start.
    fn setting(&self, _index: usize) -> layout::Setting {
        layout::Setting::default()
    }

    /// Each column's share of the width of the table named `table`; `None`, the default, is equal
    /// shares.
    fn columns(&self, _table: &str) -> Option<Vec<f64>> {
        None
    }

    /// Where the table named `table` sits across a text area `column` wide: its left edge from
    /// the area's, and its width. `None`, the default, is the whole area.
    fn table_span(&self, _table: &str, _column: f64) -> Option<(f64, f64)> {
        None
    }

    /// A cell's own padding — top, right, bottom, left — or `None` for the spacing's.
    fn cell_pad(&self, _cell: &Cell) -> Option<[f64; 4]> {
        None
    }

    /// How far down the room its row leaves a cell's text sits: `0` at the top, `0.5` halfway,
    /// `1` at the bottom (`style:vertical-align`).
    fn cell_drop(&self, _table: &str, _row: u32, _column: u32) -> f64 {
        0.0
    }

    /// The room the block keeps at the top and the foot of a page. None on screen.
    fn kept(&self, _index: usize) -> page::Kept {
        page::Kept::default()
    }

    /// The footnotes cited in the block: the character each is cited at, and the room it takes
    /// at the foot of the page that line is on, in the face's unit. None on screen.
    fn footnotes(&self, _index: usize) -> Vec<(usize, f64)> {
        Vec::new()
    }

    /// The room the rule over a page's footnotes takes, once on a page that has any; zero on
    /// screen.
    fn footnote_rule(&self) -> f64 {
        0.0
    }

    /// Whether `row` of the table named `table` is a heading row, which a printed page repeats on
    /// every page the table continues on.
    fn header_row(&self, _table: &str, _row: u32) -> bool {
        false
    }

    /// The least height of `row` of the table named `table`, in the face's unit, where its style
    /// states one.
    fn row_height(&self, _table: &str, _row: u32) -> Option<f64> {
        None
    }

    /// Whether `row` of the table named `table` keeps together, moving whole to the next page
    /// rather than splitting between lines.
    fn row_kept(&self, _table: &str, _row: u32) -> bool {
        false
    }

    /// The text area's width for the block at `index` when it is not the flow's: a block in a
    /// run of pages set wider or narrower. `None`, the default, is the flow's own.
    fn measure(&self, _index: usize) -> Option<f64> {
        None
    }
}

/// Every block set alike: one width, one provider — what the CLI (`Fixed` at `--width`) and a
/// terminal want.
pub struct Uniform<'a> {
    width: f32,
    metrics: &'a dyn Metrics,
}

impl<'a> Uniform<'a> {
    pub fn new(width: f32, metrics: &'a dyn Metrics) -> Self {
        Uniform { width, metrics }
    }
}

impl Faces for Uniform<'_> {
    fn of(&self, _index: usize, _kind: &BlockKind, _style: Option<&str>) -> (f32, &dyn Metrics) {
        (self.width, self.metrics)
    }
}

/// What an [`App::mutate`] closure returns, as its `Err`, when it changed nothing.
struct Unchanged;

/// The `Err` [`App::mutate`] answers with, unasked, for a read-only document.
trait Refusal {
    fn read_only() -> Self;
}

impl Refusal for Error {
    fn read_only() -> Self {
        Error::ReadOnly
    }
}

/// `None` is nothing to do.
impl Refusal for Option<Error> {
    fn read_only() -> Self {
        Some(Error::ReadOnly)
    }
}

impl Refusal for Unchanged {
    fn read_only() -> Self {
        Unchanged
    }
}

#[derive(Default)]
struct State {
    doc: Document,
    undo: Vec<Action>,
    redo: Vec<Action>,
    /// An input method's composition, set into its block ([`App::compose`]): the block's index
    /// and the block as it is without it.
    composing: Option<(usize, Block)>,
    /// Opened by [`App::open_read_only`]: every edit is refused until another document is opened.
    read_only: bool,
    /// The blocks the last change wrote, kept only when it was an undo or a redo ([`App::touched`]).
    touched: Option<Range<usize>>,
    /// Where typing would go on after that undo or redo ([`App::landed`]).
    landed: Option<Caret>,
}

impl State {
    /// Take the composition out of its block, if there is one; `true` if there was.
    fn uncompose(&mut self) -> bool {
        let Some((index, block)) = self.composing.take() else {
            return false;
        };
        if let Some(slot) = self.doc.blocks.get_mut(index) {
            *slot = block;
            self.doc.changes.record(changes::Changed::set(index));
        }
        true
    }

    /// The document as saved: without a composition.
    fn committed(&self) -> std::borrow::Cow<'_, Document> {
        match &self.composing {
            None => std::borrow::Cow::Borrowed(&self.doc),
            Some((index, block)) => {
                let mut doc = self.doc.clone();
                if let Some(slot) = doc.blocks.get_mut(*index) {
                    slot.clone_from(block);
                }
                std::borrow::Cow::Owned(doc)
            }
        }
    }
}

/// The word processor. Shells hold an `Arc<App>` and call these methods; every method takes
/// `&self` and the lock lives inside, as in `grind_sheet::App`.
#[derive(Default)]
pub struct App {
    state: RwLock<State>,
    observer: RwLock<Option<Arc<dyn Observer>>>,
    /// The dictionary spelling is checked against ([`App::set_lexicon`]), beside the document
    /// rather than in it.
    lexicon: RwLock<Option<Arc<dyn spell::Lexicon>>>,
    /// The grammar checker ([`App::set_checker`]), beside the lexicon.
    checker: RwLock<Option<Arc<dyn grammar::Checker>>>,
    /// Layouts already made ([`Layouts`]).
    layouts: std::sync::Mutex<Layouts>,
    /// Each paragraph style name resolved ([`App::paragraph`]), until the next change. Filled
    /// under the state's read lock and emptied under its write lock, so never stale.
    paragraphs:
        std::sync::Mutex<std::collections::HashMap<Option<String>, Arc<paragraph::Resolved>>>,
    /// [`App::counts`] block by block, as of a revision: a status line asks after every change,
    /// and only the blocks changed since are counted again.
    counts: std::sync::Mutex<Option<(u64, Vec<Counts>)>>,
    /// Whether saving scrubs names, times and machine settings ([`App::set_anonymous`]).
    anonymous: std::sync::atomic::AtomicBool,
}

/// Paragraphs already broken into lines, by everything that decides the result: the text and
/// how each run is set, the measure, the [`layout::Setting`] and who measured
/// ([`Metrics::identity`]). A page is cut by laying the document out several times over, and
/// after an edit all but one paragraph is what it was.
#[derive(Default)]
struct Layouts {
    made: std::collections::HashMap<u64, Layout>,
    /// How many characters the layouts kept hold between them.
    held: usize,
}

impl Layouts {
    // ponytail: past the ceiling everything is dropped and laid out again as it is asked for.
    // Evict the least recently used when a document of several million characters is edited.
    const CEILING: usize = 8_000_000;

    fn keep(&mut self, key: u64, layout: &Layout) {
        if self.held > Self::CEILING {
            self.made.clear();
            self.held = 0;
        }
        self.held += layout.len() + 1;
        self.made.insert(key, layout.clone());
    }
}

impl App {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_observer(&self, observer: Arc<dyn Observer>) {
        *self.observer.write().unwrap() = Some(observer);
    }

    /// Mutate, then notify with the write lock released: an observer calls straight back in to
    /// re-read. `Err` from `f` means it left the state as it was, and nobody is notified. `f`
    /// sees the document without a composition ([`App::compose`]), which an `Ok` ends.
    fn mutate<T, E: Refusal>(
        &self,
        f: impl FnOnce(&mut State) -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        self.write(true, f)
    }

    /// [`App::mutate`], refusing a read-only document only when `refuse` — opening replaces one.
    fn write<T, E: Refusal>(
        &self,
        refuse: bool,
        f: impl FnOnce(&mut State) -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        let result = {
            let mut state = self.state.write().unwrap();
            if refuse && state.read_only {
                return Err(E::read_only());
            }
            self.paragraphs.lock().unwrap().clear();
            let composed = state
                .composing
                .as_ref()
                .and_then(|(index, _)| Some((*index, state.doc.blocks.get(*index)?.clone())));
            state.uncompose();
            state.touched = None;
            state.landed = None;
            let result = f(&mut state);
            if let (Err(_), Some((index, block))) = (&result, composed)
                && let Some(slot) = state.doc.blocks.get_mut(index)
            {
                state.composing = Some((index, std::mem::replace(slot, block)));
            }
            result
        };
        if result.is_ok() {
            let observer = self.observer.read().unwrap().clone();
            if let Some(observer) = observer {
                observer.changed();
            }
        }
        result
    }

    /// Record an action and its inverse in one step. An action that moved, took out or added a
    /// note counts the notes again in the same step (`doc/text-core.md`, *Footnotes and
    /// endnotes*, decision 4).
    fn commit(state: &mut State, action: Action) -> Result<()> {
        let before: Vec<(bool, String)> = note::marks(&state.doc)
            .into_iter()
            .map(|(endnote, mark)| (endnote, mark.to_owned()))
            .collect();
        let mut inverse = state
            .doc
            .apply(action)
            .ok_or_else(|| Error::Refused(tr!("that block is not in the document").to_owned()))?;
        let moved = note::marks(&state.doc).into_iter().ne(before
            .iter()
            .map(|(endnote, mark)| (*endnote, mark.as_str())));
        if moved {
            let recount = note::recounted(&state.doc)
                .into_iter()
                .map(|(index, block)| Action::SetBlock {
                    index,
                    block: Box::new(block),
                })
                .collect::<Vec<_>>();
            if !recount.is_empty()
                && let Some(Action::Batch(mut undone)) = state.doc.apply(Action::Batch(recount))
            {
                undone.push(inverse);
                inverse = Action::Batch(undone);
            }
        }
        state.undo.push(inverse);
        state.redo.clear();
        Ok(())
    }

    // --- documents ---

    /// Replace the document. History is dropped: an undo would apply to a document that no longer
    /// exists.
    pub fn open_bytes(&self, name: &str, bytes: &[u8]) -> Result<()> {
        self.open(name, bytes, false)
    }

    /// [`App::open_bytes`], with every edit refused as [`Error::ReadOnly`] until the next open:
    /// a document to read, such as the user guide. Saving still writes a copy.
    pub fn open_read_only(&self, name: &str, bytes: &[u8]) -> Result<()> {
        self.open(name, bytes, true)
    }

    /// Whether this document was opened by [`App::open_read_only`].
    pub fn is_read_only(&self) -> bool {
        self.state.read().unwrap().read_only
    }

    fn open(&self, name: &str, bytes: &[u8], read_only: bool) -> Result<()> {
        self.open_resolving(name, bytes, read_only, &commonmark::nowhere)
    }

    /// [`App::open_bytes`] for a Markdown file whose pictures `resolve` finds
    /// ([`commonmark::beside`] the file); any other document as `open_bytes` reads it.
    pub fn open_markdown(
        &self,
        name: &str,
        bytes: &[u8],
        resolve: &commonmark::Resolve<'_>,
    ) -> Result<()> {
        self.open_resolving(name, bytes, false, resolve)
    }

    fn open_resolving(
        &self,
        name: &str,
        bytes: &[u8],
        read_only: bool,
        resolve: &commonmark::Resolve<'_>,
    ) -> Result<()> {
        self.hold(open_with(name, bytes, resolve)?, read_only)
    }

    /// Hold a document already read — an import's, which never was a file of ours.
    pub fn open_document(&self, doc: Document) -> Result<()> {
        self.hold(doc, false)
    }

    fn hold(&self, doc: Document, read_only: bool) -> Result<()> {
        self.write(false, |state| {
            state.doc = doc;
            state.undo.clear();
            state.redo.clear();
            state.read_only = read_only;
            Ok(())
        })
    }

    /// Hold the document `opened` holds, as though it had been opened here, and the layouts made
    /// of it: what a worker thread read and laid out, handed to the window's own `App`.
    pub fn take_over(&self, opened: App) -> Result<()> {
        let App { state, layouts, .. } = opened;
        let opened = state.into_inner().unwrap();
        self.write(false, |state| {
            *self.layouts.lock().unwrap() = layouts.into_inner().unwrap();
            *state = State {
                doc: opened.doc,
                read_only: opened.read_only,
                ..State::default()
            };
            Ok(())
        })
    }

    /// Whether the file this document was read from ended in the middle, so that this is only its
    /// beginning. A shell says so on opening it (`grind_open::cut_short`).
    pub fn is_cut_short(&self) -> bool {
        self.state.read().unwrap().doc.cut_short
    }

    pub fn open_file(&self, path: &Path) -> Result<()> {
        self.open_markdown(
            &path.display().to_string(),
            &std::fs::read(path)?,
            &commonmark::beside(path),
        )
    }

    /// Whether this is a Markdown document: one read from a Markdown file, which saves as
    /// Markdown and refuses formatting Markdown cannot say ([`Error::Unsayable`]).
    pub fn is_markdown(&self) -> bool {
        self.state.read().unwrap().doc.markdown.is_some()
    }

    /// The document as Markdown, and the pictures it names that are not files already: a
    /// Markdown document as its own bytes wherever it is untouched, any other exported whole.
    pub fn save_markdown(&self, pictures: &commonmark::Pictures) -> Result<commonmark::Exported> {
        let state = self.state.read().unwrap();
        let doc = state.committed();
        Ok(match &doc.markdown {
            Some(source) => source.write(&doc.blocks, pictures),
            None => commonmark::export(&doc, 0..doc.blocks.len(), pictures),
        })
    }

    /// Serialise the current document. The browser has no filesystem (rule 5), and saving is an
    /// operation, never a getter for the document.
    pub fn save_bytes(&self, form: Form) -> Result<Vec<u8>> {
        let bytes = write_bytes(&self.state.read().unwrap().committed(), form)?;
        if form == Form::Projection || !self.anonymous.load(std::sync::atomic::Ordering::Relaxed) {
            return Ok(bytes);
        }
        let moment = grind_core::Moment::fixed(|name| std::env::var_os(name));
        grind_core::odf::scrub(&bytes, &moment)
    }

    /// Take the document as it is now, to be written out on another thread while this one is
    /// edited: what a recovery copy is made of, in the form it was read in, or a package where
    /// that is none or cannot hold it. A Markdown document is Markdown, or it would come back
    /// without its own spelling, but for a picture no file holds yet.
    /// `None` once a panic has left an edit half made.
    pub fn copy_to_write(&self) -> Option<impl FnOnce() -> Result<Vec<u8>> + Send + use<>> {
        let form = self.state.read().is_ok().then(|| self.source_form())?;
        let form = form.unwrap_or(Form::Package);
        let doc = self.state.read().ok()?.committed().into_owned();
        Some(move || {
            if let Some(source) = &doc.markdown {
                let exported = source.write(&doc.blocks, &commonmark::Pictures::beside("copy.md"));
                if exported.pictures.is_empty() {
                    return Ok(exported.markdown.into_bytes());
                }
            }
            write_bytes(&doc, form).or_else(|_| write_bytes(&doc, Form::Package))
        })
    }

    /// The form the document was read in, or `None` for one that was not read from a file.
    pub fn source_form(&self) -> Option<Form> {
        let state = self.state.read().unwrap();
        match &state.doc.projection_source {
            Some(_) => Some(Form::Projection),
            None => state.doc.source.as_deref().map(|source| source.form),
        }
    }

    /// Save to `path`, in the form its name asks for: Markdown for a Markdown name
    /// ([`App::save_markdown`], new pictures in a folder beside it), ODF otherwise
    /// ([`Form::for_saving`], `in_doubt` where neither the name nor a file already there says).
    pub fn save_file(&self, path: &Path, in_doubt: Form) -> Result<()> {
        let name = path.display().to_string();
        if commonmark::is_markdown_name(&name) {
            let exported = self.save_markdown(&commonmark::Pictures::beside(&name))?;
            exported
                .save(path)
                .map_err(|e| Error::Io(std::io::Error::other(e)))?;
            return Ok(());
        }
        grind_core::atomic::write(path, &self.save_bytes(Form::for_saving(path, in_doubt))?)?;
        Ok(())
    }

    /// What the document says about itself (`office:meta`): the file it was read from, with the
    /// properties [`App::set_meta`] set since.
    pub fn meta(&self) -> grind_core::odf::Meta {
        meta_of(&self.state.read().unwrap().doc)
    }

    /// Set some of the document's properties, as one undo step; every save writes them. Fields
    /// `changes` leaves `None` keep what they say, and changes that change nothing do nothing.
    pub fn set_meta(&self, changes: &grind_core::odf::MetaChanges) -> Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        self.mutate(|state| {
            let meta = state.doc.meta.then(changes);
            Self::commit(state, Action::SetMeta { meta })
        })
    }

    /// Save with no name, no time and no machine's settings in the file, whatever it carried
    /// (`grind_core::odf::scrub`); off until set.
    pub fn set_anonymous(&self, on: bool) {
        self.anonymous
            .store(on, std::sync::atomic::Ordering::Relaxed);
    }

    // --- reading ---

    /// Read a run of blocks — the only way a shell reads content. Clamped to the document, so it
    /// is never larger than what the document already holds and needs no limit of its own:
    /// asking past the end, `0..usize::MAX` included, comes back short.
    pub fn get_viewport(&self, blocks: Range<usize>) -> Viewport {
        let state = self.state.read().unwrap();
        let end = blocks.end.min(state.doc.blocks.len());
        let start = blocks.start.min(end);
        let mut places = numbering::places(&state.doc, end);
        let items = state.doc.blocks[start..end]
            .iter()
            .enumerate()
            .map(|(offset, block)| {
                let place = std::mem::take(&mut places[start + offset]);
                BlockView {
                    label: place.label,
                    list: place.style,
                    index: start + offset,
                    id: block.id,
                    kind: block.kind.clone(),
                    style: block.style.clone(),
                    text: block.text(),
                    runs: run_views(block, &state.doc),
                    styled: block.is_styled(),
                    marks: marks(block),
                    cell: block.cell.clone(),
                    generated: block.generated.is_some(),
                }
            })
            .collect();
        Viewport {
            blocks: start..end,
            items,
        }
    }

    /// The document's revision, which [`App::changed_since`] answers from.
    pub fn revision(&self) -> u64 {
        self.state.read().unwrap().doc.changes.revision()
    }

    /// The blocks changed since `revision`, as one span; `None` when that revision is another
    /// document's or too far back to follow.
    pub fn changed_since(&self, revision: u64) -> Option<changes::Changed> {
        self.state.read().unwrap().doc.changes.since(revision)
    }

    /// The document as its projection — plain text, with the token and span maps beside it
    /// (`doc/dsl.md` §3): what a `.grind` file holds and what a source view shows. A block is
    /// `p12`, `#intro` and `§2.1.3` at once, and the span map carries all three. Nothing is
    /// written.
    pub fn project(&self) -> projection::Projection {
        projection::project(&self.state.read().unwrap().doc)
    }

    /// Where each address is in the projection this document was read from — the file as written —
    /// in file order; empty unless it was read from a `.grind`. What a language server hovers
    /// over; after an unsaved edit it still describes the file on disk.
    pub fn source_anchors(&self) -> Vec<grind_core::projection::Anchor> {
        self.state
            .read()
            .unwrap()
            .doc
            .projection_source
            .as_deref()
            .map_or_default(grind_core::projection::Source::anchors)
    }

    pub fn block_count(&self) -> usize {
        self.state.read().unwrap().doc.blocks.len()
    }

    /// What an editor puts in front of a user for one block: the text that, entered back
    /// unchanged, leaves it as it is. [`App::set_text`]'s inverse.
    pub fn input_text(&self, index: usize) -> Result<String> {
        let state = self.state.read().unwrap();
        state
            .doc
            .block(index)
            .map(Block::text)
            .ok_or_else(|| Error::Refused(tr!("no block {address}", address = loc::format(index))))
    }

    /// Resolve an address — `p12`, `#intro`, `§2.1.3` — against the document as it now is.
    pub fn resolve(&self, at: &Loc) -> Result<usize> {
        let state = self.state.read().unwrap();
        loc::resolve(&state.doc, at).map_err(|e| Error::Refused(e.to_string()))
    }

    /// Resolve a range of blocks, inclusive of both ends.
    pub fn resolve_range(&self, range: &loc::Range) -> Result<Range<usize>> {
        let state = self.state.read().unwrap();
        loc::resolve_range(&state.doc, range).map_err(|e| Error::Refused(e.to_string()))
    }

    /// Resolve an address to a [`Caret`] — a block and an offset in it, as `p12+40` names.
    pub fn resolve_caret(&self, at: &Loc) -> Result<Caret> {
        let state = self.state.read().unwrap();
        loc::resolve_caret(&state.doc, at).map_err(|e| Error::Refused(e.to_string()))
    }

    /// Where a window's caret goes for an address typed or reported — `p12+40`, `#intro`,
    /// `§2.1.3` — in the document as it now is, or what is wrong with the address.
    pub fn caret_of(&self, address: &str) -> std::result::Result<Caret, String> {
        let at = loc::parse(loc::in_body(address)).map_err(|e| e.to_string())?;
        let state = self.state.read().unwrap();
        loc::resolve_caret(&state.doc, &at).map_err(|e| e.to_string())
    }

    /// Resolve a range of characters, as [`App::erase`] takes it. An end without an offset means
    /// the end of its block, so `p3` is all of p3's text.
    pub fn resolve_caret_range(&self, range: &loc::Range) -> Result<(Caret, Caret)> {
        let state = self.state.read().unwrap();
        loc::resolve_caret_range(&state.doc, range).map_err(|e| Error::Refused(e.to_string()))
    }

    /// The blocks belonging to the heading at `index`: itself and everything up to the next
    /// heading at the same level or higher; `None` if it is not a heading. Computed, since the
    /// body has no such container (`doc/odt-format.md` §2), so `grind text move report.fodt §3.2
    /// §1` moves a section.
    pub fn section(&self, index: usize) -> Option<Range<usize>> {
        self.state.read().unwrap().doc.section(index)
    }

    /// Every heading, with its computed outline path.
    pub fn outline(&self) -> Vec<Heading> {
        let state = self.state.read().unwrap();
        state
            .doc
            .outline()
            .filter_map(|(index, level)| {
                Some(Heading {
                    index,
                    level,
                    path: loc::outline_path(&state.doc, index)?,
                    text: state.doc.block(index)?.text(),
                })
            })
            .collect()
    }

    /// Every block carrying direct formatting or a named style of its own — the answer to "why is
    /// this paragraph different?" (`doc/suite.md`).
    pub fn formatting(&self) -> Vec<BlockView> {
        self.get_viewport(0..self.block_count())
            .iter()
            .filter(|b| b.styled)
            .cloned()
            .collect()
    }

    /// Every occurrence of `needle`, case-sensitively, in document order, footnotes and endnotes
    /// included.
    pub fn find(&self, needle: &str) -> Vec<Match> {
        if needle.is_empty() {
            return Vec::new();
        }
        let state = self.state.read().unwrap();
        hits_in(&state.doc, |text| {
            // `match_indices` gives bytes; addresses count characters.
            text.match_indices(needle)
                .map(|(at, _)| text[..at].chars().count())
                .collect()
        })
    }

    /// [`App::find`], ignoring case. Folded one character at a time to its first lowercase
    /// character, so a hit is as many characters as the needle; `ß` does not match `SS`.
    pub fn find_ignoring_case(&self, needle: &str) -> Vec<Match> {
        let fold = |c: char| c.to_lowercase().next().unwrap_or(c);
        let needle: Vec<char> = needle.chars().map(fold).collect();
        if needle.is_empty() {
            return Vec::new();
        }
        let state = self.state.read().unwrap();
        hits_in(&state.doc, |text| {
            let chars: Vec<char> = text.chars().map(fold).collect();
            let mut starts = Vec::new();
            let mut at = 0;
            // Non-overlapping, left to right — the same hits `match_indices` gives `find`.
            while at + needle.len() <= chars.len() {
                if chars[at..at + needle.len()] == needle[..] {
                    starts.push(at);
                    at += needle.len();
                } else {
                    at += 1;
                }
            }
            starts
        })
    }

    pub fn counts(&self) -> Counts {
        let state = self.state.read().unwrap();
        let blocks = &state.doc.blocks;
        let mut kept = self.counts.lock().unwrap();
        let each = match kept.take() {
            Some((revision, mut each)) if let Some(changed) = state.doc.changes.since(revision) => {
                let replaced = changed.blocks.start..changed.blocks.start + changed.before;
                each.splice(replaced, blocks[changed.blocks].iter().map(Counts::of));
                each
            }
            _ => blocks.iter().map(Counts::of).collect(),
        };
        let counts = each.iter().copied().fold(Counts::default(), Counts::add);
        *kept = Some((state.doc.changes.revision(), each));
        counts
    }

    /// What the span from `from` to `to` holds, in either order: every block it touches counts
    /// as one, and a span within one block is still one block. Equal carets count nothing.
    pub fn counts_between(&self, from: Caret, to: Caret) -> Counts {
        let (from, to) = (from.min(to), from.max(to));
        if from == to {
            return Counts::default();
        }
        let state = self.state.read().unwrap();
        let last = to.block.min(state.doc.blocks.len().saturating_sub(1));
        let blocks = state.doc.blocks.get(from.block..=last).unwrap_or_default();
        blocks
            .iter()
            .enumerate()
            .map(|(i, block)| {
                let start = if i == 0 { from.offset } else { 0 };
                let end = if from.block + i == to.block {
                    to.offset
                } else {
                    usize::MAX
                };
                Counts::part(block, start..end.max(start))
            })
            .fold(Counts::default(), Counts::add)
    }

    /// What changed from `before` to this document, block by block ([`diff`]). A read of both.
    pub fn diff(&self, before: &App) -> diff::Diff {
        if std::ptr::eq(self, before) {
            return diff::Diff::default();
        }
        let after = self.state.read().unwrap();
        let earlier = before.state.read().unwrap();
        diff::diff(&earlier.doc, &after.doc)
    }

    /// Bring in what `mine` changed since `base`, the version both this document and `mine` were
    /// made from (`doc/merge.md`), as one undo step. `settle` is asked about everything both
    /// changed differently; where it leaves one open nothing is changed, and
    /// [`Outcome::clashes`] says what there is to settle.
    ///
    /// The document stays the one its file has, so it saves over that file. Only a clash about
    /// all of it, settled for `mine`, puts `mine`'s in its place and drops the history.
    pub fn merge_changes(
        &self,
        base: &App,
        mine: &App,
        settle: &dyn Fn(&Clash) -> Option<Side>,
    ) -> Result<Outcome> {
        let of = |app: &App| app.state.read().unwrap().committed().into_owned();
        let (base, mine) = (of(base), of(mine));
        let mut outcome = Outcome::default();
        let merged = self.mutate(|state| {
            let merged = merge::merge(&base, &mine, &mut state.doc, settle).map_err(Some)?;
            outcome = merged.outcome;
            if !outcome.changed {
                return Err(None);
            }
            if let Some(instead) = merged.instead {
                state.doc = instead;
                state.undo.clear();
                state.redo.clear();
            }
            match merged.action {
                Some(action) => Self::commit(state, action).map_err(Some),
                None => Ok(()),
            }
        });
        match merged {
            Err(Some(error)) => Err(error),
            _ => Ok(outcome),
        }
    }

    /// Check the document against [`lint`]'s rules (`doc/dsl.md` §4.3). A read: nothing is stored.
    /// With a [`spell::Lexicon`] attached the `misspelt` rule runs too, and with a grammar
    /// checker `grammar` and `style`. A document read from a
    /// `.grind` gets each finding's line and column in that file
    /// ([`grind_core::lint::Report::locate_in`]).
    pub fn lint(&self, options: &grind_core::lint::Options) -> grind_core::lint::Report {
        let lexicon = self.lexicon.read().unwrap().clone();
        let checker = self.checker.read().unwrap().clone();
        let language = self.language();
        let doc = &self.state.read().unwrap().doc;
        lint::located(
            doc,
            options,
            lexicon.as_deref(),
            checker.as_deref(),
            language.as_deref(),
        )
    }

    /// [`App::lint`] of the document as it is now, to be run on another thread: from a copy, so
    /// that the document can be edited meanwhile.
    pub fn lint_apart(
        &self,
    ) -> impl FnOnce(&grind_core::lint::Options) -> grind_core::lint::Report + Send + use<> {
        let lexicon = self.lexicon.read().unwrap().clone();
        let checker = self.checker.read().unwrap().clone();
        let language = self.language();
        let doc = self.state.read().unwrap().doc.clone();
        move |options| {
            lint::located(
                &doc,
                options,
                lexicon.as_deref(),
                checker.as_deref(),
                language.as_deref(),
            )
        }
    }

    /// Every bookmark a person named, and the block it sits in: a table of contents' anchors are
    /// left out.
    pub fn bookmarks(&self) -> Vec<(String, usize)> {
        let state = self.state.read().unwrap();
        state
            .doc
            .bookmarks
            .iter()
            .filter(|(name, _)| !app::contents::is_anchor(name))
            .filter_map(|(name, id)| Some((name.clone(), state.doc.index_of(*id)?)))
            .collect()
    }

    // --- editing ---

    /// Replace a block's text, keeping its kind and style.
    pub fn set_text(&self, index: usize, text: &str) -> Result<()> {
        self.mutate(|state| {
            let mut block = block_at(state, index)?;
            // Bookmarks are anchors, not content, so retyping a paragraph keeps them.
            block.runs.retain(|r| matches!(r, Run::Bookmark { .. }));
            if !text.is_empty() {
                block.runs.push(Run::plain(text));
            }
            Self::commit(
                state,
                Action::SetBlock {
                    index,
                    block: Box::new(block),
                },
            )
        })
    }

    /// Insert text at a caret — what typing does. One of the caret-level edits a continuous-flow
    /// editor is built from ([`App::erase`], [`App::split_block`], [`App::join_block`]);
    /// [`App::set_text`] replaces a whole block, as a script does.
    ///
    /// The text takes the style of the run at the caret, preferring the one to its left, so typing
    /// at the end of a bold word continues bold. A hyperlink is carried only inside one: text
    /// typed at a link's edge is not part of it ([`App::char_style`] reads by the same rule).
    pub fn insert_text(&self, at: Caret, text: &str) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        self.mutate(|state| {
            let mut block = block_at(state, at.block)?;
            let offset = at.offset.min(block.len());
            let (mut runs, tail) = model::split_runs(&block.runs, offset);
            let (style, props, href) = caret_formatting(&runs, &tail);
            runs.push(Run::Text {
                text: text.to_owned(),
                style,
                props,
                href,
            });
            runs.extend(tail);
            model::coalesce(&mut runs);
            block.runs = runs;
            Self::commit(
                state,
                Action::SetBlock {
                    index: at.block,
                    block: Box::new(block),
                },
            )
        })
    }

    /// Type text at a caret, reading the markdown-shaped notation as each character lands
    /// ([`crate::markdown`]): `**bold**` becomes bold and its markers go, `` `code` `` becomes
    /// monospace, `# ` makes a heading, three backticks fence a code block. Opt-in: [`App::insert_text`]
    /// keeps asterisks as asterisks. One action, so one undo takes back the whole of `**bold**`.
    ///
    /// `resume` ends the notation where its marker does: after a closing marker the next character
    /// would join the formatted run, so [`Typed::resume`] carries the formatting from before the
    /// span. Hand it back on the next call; a whole string typed in one call handles this between
    /// its characters.
    pub fn type_markdown(
        &self,
        at: Caret,
        text: &str,
        resume: Option<&CharStyle>,
    ) -> Result<Typed> {
        if text.is_empty() {
            return Ok(Typed {
                caret: at,
                resume: resume.cloned(),
            });
        }
        let mut resume = resume.cloned();
        let last = text.chars().count() - 1;
        self.mutate(|state| {
            let mut block = block_at(state, at.block)?;
            let mut caret = at.offset.min(block.len());
            let language = block_language(state, &block);
            let commonmark = state.doc.markdown.is_some();
            // The last keystroke as typed, when typography replaced it: its own undo step, so one
            // undo gives `--` back for `–`.
            let mut literal = None;
            for (i, c) in text.chars().enumerate() {
                let mut buffer = [0u8; 4];
                let typed = c.encode_utf8(&mut buffer);
                // The character itself, in the caret's formatting or in what the last completed
                // span went back to.
                let (mut runs, tail) = model::split_runs(&block.runs, caret);
                let (style, props, href) = match resume.take() {
                    Some(props) => (None, props, None),
                    None => caret_formatting(&runs, &tail),
                };
                runs.push(Run::Text {
                    text: typed.to_owned(),
                    style,
                    props,
                    href,
                });
                runs.extend(tail);
                model::coalesce(&mut runs);
                block.runs = runs;
                caret += 1;

                if let Some((from, with)) = typographic(&block, caret, language.as_deref()) {
                    if i == last {
                        literal = Some(block.clone());
                    }
                    block.runs = replaced(&block, from, caret, with);
                    caret = from + with.chars().count();
                    continue;
                }
                // And now: did that character *finish* something?
                resume = apply_notation(&mut block, &mut caret, commonmark);
            }
            if let Some(literal) = literal {
                Self::commit(
                    state,
                    Action::SetBlock {
                        index: at.block,
                        block: Box::new(literal),
                    },
                )?;
            }
            Self::commit(
                state,
                Action::SetBlock {
                    index: at.block,
                    block: Box::new(block),
                },
            )?;
            Ok(Typed {
                caret: Caret {
                    block: at.block,
                    offset: caret,
                },
                resume,
            })
        })
    }

    /// Erase the characters between two carets — what Delete over a selection does. Erasing from
    /// the middle of p3 to the middle of p5 leaves one block with p3's kind and style, as one undo
    /// step. A table goes only when the span holds all of it; otherwise the cells reached are
    /// emptied and stay, and no text crosses a cell's edge.
    ///
    /// Bookmarks inside the span survive, collapsed to the caret, as [`App::set_text`] keeps them;
    /// a block removed entirely takes its anchors with it, as [`App::delete`] does. Returns the
    /// characters removed, each closed block boundary counting one, as [`Document::text`] counts
    /// it.
    pub fn erase(&self, from: Caret, to: Caret) -> Result<usize> {
        self.mutate(|state| {
            if to < from {
                return Err(Error::Refused(tr!("that range runs backwards").to_owned()));
            }
            let first = block_at(state, from.block)?;
            let last = block_at(state, to.block)?;
            let start = from.offset.min(first.len());
            let end = to.offset.min(last.len());
            if from.block == to.block && start == end {
                return Ok(0);
            }

            // A table goes when all of it is in the span, and text outside it is left to stand in.
            let whole = from.block + usize::from(start > 0 || last.cell.is_some())
                ..to.block + usize::from(end == last.len() && first.cell.is_none());
            let mut removed = 0;
            let mut left: Vec<Option<Block>> = Vec::new();
            // The block that what follows a closed boundary goes on in, among `left`.
            let mut open = 0;
            for (index, block) in (from.block..).zip(&state.doc.blocks[from.block..=to.block]) {
                if whole_table(&state.doc, index, &whole) {
                    removed += block.len() + 1;
                    left.push(None);
                    continue;
                }
                let start = if index == from.block { start } else { 0 };
                let end = if index == to.block { end } else { block.len() };
                let (mut runs, rest) = model::split_runs(&block.runs, start);
                let (cut, tail) = model::split_runs(&rest, end - start);
                removed += end - start;
                let into = left.get_mut(open).and_then(Option::as_mut);
                let into = into.filter(|into| Cell::same(into.cell.as_ref(), block.cell.as_ref()));
                if into.is_none() || index == to.block {
                    let anchors = cut.into_iter();
                    runs.extend(anchors.filter(|run| matches!(run, Run::Bookmark { .. })));
                }
                runs.extend(tail);
                if let Some(into) = into {
                    removed += 1;
                    into.runs.extend(runs);
                    left.push(None);
                } else {
                    open = left.len();
                    left.push(Some(Block {
                        runs,
                        ..block.clone()
                    }));
                }
            }
            if removed == 0 {
                return Ok(0);
            }

            let mut batch = Vec::new();
            let mut index = from.block;
            for (block, was) in left.into_iter().zip(&state.doc.blocks[from.block..]) {
                // Each removal shifts the rest down, so the same index removes the next one.
                let Some(mut block) = block else {
                    batch.push(Action::RemoveBlock { index });
                    continue;
                };
                model::coalesce(&mut block.runs);
                if block != *was {
                    let block = Box::new(block);
                    batch.push(Action::SetBlock { index, block });
                }
                index += 1;
            }
            Self::commit(state, Action::Batch(batch))?;
            Ok(removed)
        })
    }

    /// Split a block at a caret — what Return does. The second half keeps the first's kind and
    /// style, so Return in a list item makes another item at the same depth. A heading split at
    /// its very end leaves a body paragraph behind it; split in the middle, it makes two headings.
    pub fn split_block(&self, at: Caret) -> Result<()> {
        self.mutate(|state| {
            let (block, second) = Self::split_parts(state, at)?;
            Self::commit_split(state, at.block, block, second)
        })
    }

    /// What Enter does at `at`: [`App::split_block`], except that an empty list item leaves its
    /// list a level instead, as a second Enter after the last item does. Returns where the caret
    /// goes. One undo step.
    pub fn enter(&self, at: Caret) -> Result<Caret> {
        let empty_item = self
            .get_viewport(at.block..at.block + 1)
            .get(at.block)
            .filter(|view| view.text.is_empty())
            .and_then(|view| match view.kind {
                BlockKind::ListItem { .. } => indent_kind(&view.kind, 0, -1),
                _ => None,
            });
        if let Some(kind) = empty_item {
            self.set_kind(at.block, kind)?;
            return Ok(Caret {
                block: at.block,
                offset: 0,
            });
        }
        self.split_block(at)?;
        Ok(Caret {
            block: at.block + 1,
            offset: 0,
        })
    }

    /// Split the block at `at` and start a page with the second part — Ctrl+Enter, as Writer
    /// does it (`doc/odt-format.md` §5c fact 58). One undo step. Backspace at the front of the
    /// new page's first block joins them again, and the break goes with the join.
    pub fn break_page(&self, at: Caret) -> Result<()> {
        self.mutate(|state| {
            sayable(state, Some(tr!("a page break")))?;
            let (block, mut second) = Self::split_parts(state, at)?;
            second.page_break = true;
            Self::commit_split(state, at.block, block, second)
        })
    }

    /// Start a page at block `index`, or no longer. A break this suite made goes as it came; one
    /// the block's automatic style says, and nothing else, goes with the style — the block takes
    /// that style's parent, which is Writer's own Ctrl+Enter undone. A break a named style or a
    /// fuller automatic style carries is refused: it is the style's to change.
    pub fn set_page_break(&self, index: usize, on: bool) -> Result<()> {
        self.mutate(|state| {
            sayable(state, on.then_some(tr!("a page break")))?;
            let mut block = block_at(state, index)?;
            if on {
                if block.page_break {
                    return Ok(());
                }
                block.page_break = true;
            } else if block.page_break {
                block.page_break = false;
            } else {
                let only_break = paragraph::ParagraphProps {
                    break_before: Some("page".to_owned()),
                    ..Default::default()
                };
                let own = block
                    .style
                    .as_deref()
                    .and_then(|name| state.doc.paragraph_styles.get(name));
                match own {
                    Some(style) if style.automatic && style.props == only_break => {
                        block.style.clone_from(&style.parent);
                    }
                    _ => {
                        return Err(Error::Refused(
                            tr!("that page break is the paragraph style's own; change the style")
                                .to_owned(),
                        ));
                    }
                }
            }
            Self::commit(
                state,
                Action::SetBlock {
                    index,
                    block: Box::new(block),
                },
            )
        })
    }

    /// The two blocks a split at `at` makes, the first in the place of the one split.
    /// `block` back at `index` and `second` after it, one undo step. A heading's second half stays
    /// in the list the first is in, an item of its own: a heading is in a list only by its mark.
    fn commit_split(state: &mut State, index: usize, block: Block, second: Block) -> Result<()> {
        let mark = state
            .doc
            .list_marks
            .get(&block.id)
            .filter(|mark| {
                mark.in_list.is_some() && matches!(second.kind, BlockKind::Heading { .. })
            })
            .map(|mark| numbering::ListMark {
                first: true,
                start: None,
                nested: false,
                ..mark.clone()
            });
        let id = second.id;
        Self::commit(
            state,
            Action::Batch(vec![
                Action::SetBlock {
                    index,
                    block: Box::new(block),
                },
                Action::InsertBlock {
                    index: index + 1,
                    block: Box::new(second),
                },
            ]),
        )?;
        // Undo leaves the mark behind with no block to wear it, and redo brings the block back.
        if let Some(mark) = mark {
            state.doc.list_marks.insert(id, mark);
        }
        Ok(())
    }

    fn split_parts(state: &mut State, at: Caret) -> Result<(Block, Block)> {
        let mut block = block_at(state, at.block)?;
        let offset = at.offset.min(block.len());
        let (mut head, mut tail) = model::split_runs(&block.runs, offset);
        model::coalesce(&mut head);
        model::coalesce(&mut tail);

        let id = state.doc.next_id();
        let mut second = Block::new(id, block.kind.clone());
        second.style.clone_from(&block.style);
        // And its table cell: Return inside a cell makes a second block in that cell, or the
        // table would be cut in two at the caret (`model::Cell`).
        second.cell.clone_from(&block.cell);
        second.runs = tail;
        if second.is_empty() && matches!(block.kind, BlockKind::Heading { .. }) {
            second.kind = BlockKind::Paragraph;
            // Only the kind and style change; the cell stays. A body paragraph wearing
            // `Heading_20_1` would look like a heading without being one.
            second.style = None;
        }
        block.runs = head;
        Ok((block, second))
    }

    /// Join a block with the one after it — Backspace at the front of a block. The first block's
    /// kind and style survive, so backspacing at the front of a paragraph after a heading pulls
    /// the text into the heading.
    pub fn join_block(&self, index: usize) -> Result<()> {
        self.mutate(|state| {
            let mut block = block_at(state, index)?;
            let next = state.doc.block(index + 1).cloned().ok_or_else(|| {
                Error::Refused(tr!(
                    "nothing follows {address}",
                    address = loc::format(index)
                ))
            })?;
            // Never across a table cell's edge: the survivor's cell would swallow the other's text
            // and leave a cell with no block, which a save writes as an empty cell. Backspace at
            // the front of a cell does nothing in every word processor.
            let same_cell = match (&block.cell, &next.cell) {
                (None, None) => true,
                (Some(a), Some(b)) => a.is_same(b),
                _ => false,
            };
            if !same_cell {
                return Err(Error::Refused(tr!(
                    "{address} and the block after it are in different table cells",
                    address = loc::format(index)
                )));
            }
            block.runs.extend(next.runs);
            model::coalesce(&mut block.runs);
            Self::commit(
                state,
                Action::Batch(vec![
                    Action::SetBlock {
                        index,
                        block: Box::new(block),
                    },
                    Action::RemoveBlock { index: index + 1 },
                ]),
            )
        })
    }

    /// Replace every occurrence of `needle`, in footnotes and endnotes too, except in a note holding
    /// more than text, which editing would lose. Returns how many blocks changed.
    pub fn replace(&self, needle: &str, with: &str) -> Result<usize> {
        if needle.is_empty() {
            return Ok(0);
        }
        self.mutate(|state| {
            let mut batch = Vec::new();
            for index in 0..state.doc.blocks.len() {
                if generated(state, index) {
                    continue;
                }
                let mut block = block_at(state, index)?;
                let mut hit = replaced_in(&mut block.runs, needle, with);
                for run in &mut block.runs {
                    if let Run::Note(note) = run
                        && note
                            .paragraphs
                            .iter()
                            .any(|p| p.text(1, 1).contains(needle))
                        && let Some(mut blocks) = note.blocks(&mut state.doc)
                    {
                        let mut changed = false;
                        for text in &mut blocks {
                            changed |= replaced_in(&mut text.runs, needle, with);
                        }
                        if changed {
                            **note = note.with_blocks(&blocks);
                            hit = true;
                        }
                    }
                }
                if hit {
                    batch.push(Action::SetBlock {
                        index,
                        block: Box::new(block),
                    });
                }
            }
            let changed = batch.len();
            if changed > 0 {
                Self::commit(state, Action::Batch(batch))?;
            }
            Ok(changed)
        })
    }

    /// Put a bookmark on a block, or with `None` remove one by name. It moves with the text, so
    /// `#intro` keeps naming the same place.
    pub fn set_bookmark(&self, name: &str, index: Option<usize>) -> Result<bool> {
        self.mutate(|state| {
            sayable(state, index.map(|_| "a bookmark"))?;
            let mut batch = Vec::new();
            // Remove an existing anchor of this name first, so setting one twice moves it.
            for i in 0..state.doc.blocks.len() {
                if generated(state, i) {
                    continue;
                }
                let mut block = block_at(state, i)?;
                let before = block.runs.len();
                block
                    .runs
                    .retain(|r| !matches!(r, Run::Bookmark { name: n } if n == name));
                if block.runs.len() != before {
                    batch.push(Action::SetBlock {
                        index: i,
                        block: Box::new(block),
                    });
                }
            }
            let existed = !batch.is_empty();
            if let Some(index) = index {
                let mut block = block_at(state, index)?;
                // A block already in the batch is edited from the batch's version, or this
                // insertion would undo the removal above.
                if let Some(Action::SetBlock { block: pending, .. }) = batch
                    .iter()
                    .find(|a| matches!(a, Action::SetBlock { index: i, .. } if *i == index))
                {
                    block = (**pending).clone();
                }
                block.runs.insert(
                    0,
                    Run::Bookmark {
                        name: name.to_owned(),
                    },
                );
                batch.retain(|a| !matches!(a, Action::SetBlock { index: i, .. } if *i == index));
                batch.push(Action::SetBlock {
                    index,
                    block: Box::new(block),
                });
            }
            if batch.is_empty() {
                return Ok(false);
            }
            Self::commit(state, Action::Batch(batch))?;
            Ok(existed || index.is_some())
        })
    }

    // --- history ---

    /// Undo the last change. `false` if there was nothing to undo.
    pub fn undo(&self) -> bool {
        self.mutate(|state| {
            let Some(action) = state.undo.pop() else {
                return Err(Unchanged);
            };
            // The inverse of an inverse is the original, so this is also the redo entry.
            Ok(match state.doc.apply(action) {
                Some(inverse) => {
                    state.touched = inverse.landed();
                    state.landed = inverse.caret(&state.doc);
                    state.redo.push(inverse);
                    true
                }
                None => false,
            })
        })
        .unwrap_or(false)
    }

    /// Redo the last undone change. `false` if there was nothing to redo.
    pub fn redo(&self) -> bool {
        self.mutate(|state| {
            let Some(action) = state.redo.pop() else {
                return Err(Unchanged);
            };
            Ok(match state.doc.apply(action) {
                Some(inverse) => {
                    state.touched = inverse.landed();
                    state.landed = inverse.caret(&state.doc);
                    state.undo.push(inverse);
                    true
                }
                None => false,
            })
        })
        .unwrap_or(false)
    }

    /// The blocks the last change touched, if that change was an undo or a redo — what a shell
    /// lights up so the user sees what came back. Empty paragraphs have nothing to light, so
    /// the one before them comes along.
    pub fn touched(&self) -> Option<Range<usize>> {
        let state = self.state.read().unwrap();
        let blocks = state.touched.clone()?;
        let empty = |blocks: &[Block]| blocks.iter().all(Block::is_empty);
        let nothing = state.doc.blocks.get(blocks.clone()).is_some_and(empty);
        Some(blocks.start.saturating_sub(usize::from(nothing))..blocks.end)
    }

    /// Where the caret goes after an undo or a redo that changed one block's text: the end of what
    /// changed. `None` for any other step, which leaves the caret where it is.
    pub fn landed(&self) -> Option<Caret> {
        self.state.read().unwrap().landed
    }

    /// What [`App::undo`] would take back, as a menu names it after *Undo* — `Typing`.
    pub fn undo_name(&self) -> Option<&'static str> {
        let state = self.state.read().unwrap();
        state
            .undo
            .last()
            .map(|a| grind_core::said(a.name(&state.doc, true)))
    }

    /// What [`App::redo`] would bring back, as a menu names it after *Redo*.
    pub fn redo_name(&self) -> Option<&'static str> {
        let state = self.state.read().unwrap();
        state
            .redo
            .last()
            .map(|a| grind_core::said(a.name(&state.doc, false)))
    }

    pub fn can_undo(&self) -> bool {
        !self.state.read().unwrap().undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.state.read().unwrap().redo.is_empty()
    }
}

/// One hyperlink, whole — what [`App::link_at`] finds around a caret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub from: Caret,
    pub to: Caret,
    /// `xlink:href`, verbatim: a URL, or `#name` for a bookmark in this document.
    pub href: String,
}

fn run_href(run: &Run) -> Option<&str> {
    match run {
        Run::Text { href, .. } => href.as_deref(),
        _ => None,
    }
}

/// What [`App::type_markdown`] did: where the caret ended up, and what the next character typed
/// there must be set in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typed {
    pub caret: Caret,
    /// `Some` when the last character closed an emphasis — see [`App::type_markdown`].
    pub resume: Option<CharStyle>,
}

/// Read the notation off a block just typed into and apply whatever it completed, in memory, so
/// `**bold**` is one `SetBlock` and one undo step. Returns the formatting the next character
/// needs, `None` when nothing completed.
///
/// In a Markdown document (`commonmark`) the notation is CommonMark's, where `__x__` is bold, and
/// Markdown carried as source takes none of it.
fn apply_notation(block: &mut Block, caret: &mut usize, commonmark: bool) -> Option<CharStyle> {
    if markdown::is_source(block.style.as_deref()) {
        return None;
    }
    let text = block.text();

    // A fence toggles the block between preformatted and plain, and removes its three markers.
    if markdown::is_fence(&text, *caret) {
        block.runs = without(block, 0, *caret);
        *caret = 0;
        block.style = if markdown::is_preformatted(block.style.as_deref()) {
            None
        } else {
            Some(markdown::PREFORMATTED.to_owned())
        };
        return None;
    }

    // `# `, `- ` and `1. ` — the block's own kind, and the prefix gone.
    if let Some((width, kind)) = markdown::block_prefix(&text, *caret) {
        block.runs = without(block, 0, width);
        *caret -= width;
        block.kind = kind;
        return None;
    }

    // `[label](target)`: the markers go and the label is linked, keeping its formatting. The next
    // character is typed outside the link by `link_around`'s rule; the label's formatting is
    // handed back regardless, which ends a span.
    if let Some(found) = markdown::linked(&text, *caret) {
        let before = props_at(block, found.open);
        block.runs = without(block, found.end, found.close);
        block.runs = without(block, found.open, found.start);
        let end = found.open + (found.end - found.start);
        if let Some(runs) = relinked(block, found.open, end, Some(&found.href)) {
            block.runs = runs;
        }
        *caret = end;
        return Some(before);
    }

    let found = markdown::emphasised(&text, *caret)?;
    // The span's formatting before emphasis, read from the opening marker, which was typed in the
    // surrounding formatting.
    let before = props_at(block, found.open);
    // The closing marker first: removing the opening one would shift these offsets.
    block.runs = without(block, found.end, found.close);
    block.runs = without(block, found.open, found.start);
    let end = found.open + (found.end - found.start);
    let emphasis = match found.emphasis {
        markdown::Emphasis::Underline if commonmark => markdown::Emphasis::Bold,
        emphasis => emphasis,
    };
    if let Some(runs) = restyled(block, found.open, end, &emphasis.style()) {
        block.runs = runs;
    }
    *caret = end;
    Some(before)
}

/// What [`typography::substitution`] makes of the character before `caret`, except in a code
/// paragraph or a monospace run, where quotes and dashes are meant as typed.
fn typographic(
    block: &Block,
    caret: usize,
    language: Option<&str>,
) -> Option<(usize, &'static str)> {
    if markdown::is_literal(block.style.as_deref())
        || props_at(block, caret).font_family.as_deref() == Some(markdown::MONOSPACE)
    {
        return None;
    }
    typography::substitution(&block.text(), caret, language)
}

/// The language a block's paragraph style states, or the document's. `none` and `zxx` are no
/// language the quotation marks know, so English's are typed in them as in any other.
fn block_language(state: &State, block: &Block) -> Option<String> {
    paragraph::resolve(
        &state.doc.paragraph_styles,
        &state.doc.default_paragraph,
        block.style.as_deref().or(Some("Standard")),
    )
    .language
}

/// A block's runs with `from..to` replaced by `with`, in the formatting of the first character
/// replaced.
/// `needle` replaced in every text run of `runs`; whether there was one.
fn replaced_in(runs: &mut [Run], needle: &str, with: &str) -> bool {
    let mut hit = false;
    for run in runs {
        if let Run::Text { text, .. } = run
            && text.contains(needle)
        {
            *text = text.replace(needle, with);
            hit = true;
        }
    }
    hit
}

fn replaced(block: &Block, from: usize, to: usize, with: &str) -> Vec<Run> {
    let (mut head, rest) = model::split_runs(&block.runs, from);
    let (middle, tail) = model::split_runs(&rest, to.saturating_sub(from));
    let (style, props, href) = caret_formatting(&[], &middle);
    head.push(Run::Text {
        text: with.to_owned(),
        style,
        props,
        href,
    });
    head.extend(tail);
    model::coalesce(&mut head);
    head
}

/// A block's runs with the characters in `from..to` removed.
fn without(block: &Block, from: usize, to: usize) -> Vec<Run> {
    let (mut head, rest) = model::split_runs(&block.runs, from);
    let (_, tail) = model::split_runs(&rest, to.saturating_sub(from));
    head.extend(tail);
    model::coalesce(&mut head);
    head
}

/// The direct formatting of the run covering `offset` — what text after a closing marker goes back
/// to.
fn props_at(block: &Block, offset: usize) -> CharStyle {
    let (head, tail) = model::split_runs(&block.runs, offset);
    caret_formatting(&head, &tail).1
}

/// The style and hyperlink newly typed text takes, from the runs either side of the caret: the
/// run before decides, or at the front of a block the run after. A tab, a break or a bookmark
/// carries no formatting, so the search is for the nearest text run, stopping at anything else.
fn caret_formatting(head: &[Run], tail: &[Run]) -> (Option<String>, CharStyle, Option<String>) {
    let neighbour = head.last().or_else(|| tail.first());
    match neighbour {
        Some(Run::Text { style, props, .. }) => (
            style.clone(),
            props.clone(),
            link_around(head, tail).map(str::to_owned),
        ),
        _ => (None, CharStyle::default(), None),
    }
}

/// The link a caret is strictly inside — the same target on both sides — or `None`. What typed
/// text joins ([`App::insert_text`]).
fn link_around<'a>(head: &'a [Run], tail: &[Run]) -> Option<&'a str> {
    let href = |run: Option<&Run>| match run {
        Some(Run::Text { href, .. }) => href.clone(),
        _ => None,
    };
    let left = match head.last() {
        Some(Run::Text { href, .. }) => href.as_deref()?,
        _ => return None,
    };
    (href(tail.first()).as_deref() == Some(left)).then_some(left)
}

/// This block's runs with `start..end` linked to `href` (or unlinked), or `None` when nothing
/// changes — [`restyled`]'s twin.
fn relinked(block: &Block, start: usize, end: usize, href: Option<&str>) -> Option<Vec<Run>> {
    let len = block.len();
    let (start, end) = (start.min(len), end.min(len));
    if start >= end {
        return None;
    }
    let (head, rest) = model::split_runs(&block.runs, start);
    let (mut middle, tail) = model::split_runs(&rest, end - start);
    let mut changed = false;
    for run in &mut middle {
        if let Run::Text { href: own, .. } = run
            && own.as_deref() != href
        {
            *own = href.map(str::to_owned);
            changed = true;
        }
    }
    if !changed {
        return None;
    }
    let mut runs = head;
    runs.extend(middle);
    runs.extend(tail);
    model::coalesce(&mut runs);
    Some(runs)
}

/// Break one block into lines in the face that block is set in — [`lay_out`] with the width and
/// provider looked up in `faces`, so every caret operation asks the same way.
fn set_out(
    block: &Block,
    index: usize,
    faces: &dyn Faces,
    doc: &model::Document,
    layouts: &std::sync::Mutex<Layouts>,
) -> Layout {
    let (width, metrics) = faces.of(index, &block.kind, block.style.as_deref());
    lay_out_kept(block, width, metrics, &faces.setting(index), doc, layouts)
}

/// [`lay_out_set`], or the layout the same question got before.
fn lay_out_kept(
    block: &Block,
    width: f32,
    metrics: &dyn Metrics,
    setting: &layout::Setting,
    doc: &model::Document,
    layouts: &std::sync::Mutex<Layouts>,
) -> Layout {
    use std::hash::{Hash, Hasher};
    let Some(identity) = metrics.identity() else {
        return lay_out_set(block, width, metrics, setting, doc);
    };
    let mut key = std::collections::hash_map::DefaultHasher::new();
    identity.hash(&mut key);
    width.to_bits().hash(&mut key);
    setting.hash(&mut key);
    // Each run as `lay_out_set` measures it.
    for (run, shown) in block.runs.iter().zip(measured(block, doc)) {
        (laid_out(block, run, doc), shown).hash(&mut key);
    }
    let key = key.finish();
    if let Some(made) = layouts.lock().unwrap().made.get(&key) {
        return made.clone();
    }
    let layout = lay_out_set(block, width, metrics, setting, doc);
    layouts.lock().unwrap().keep(key, &layout);
    layout
}

/// What each of `block`'s runs is measured as: its named style under its direct formatting, and
/// whether it carries on the word the run before it ended in.
fn measured(block: &Block, doc: &model::Document) -> Vec<grind_core::style::TextStyle> {
    let named = &doc.char_styles;
    let mut last: Option<char> = None;
    block
        .runs
        .iter()
        .enumerate()
        .map(|(index, run)| {
            let mut metrics = match (run, citation(run, doc)) {
                (Run::Text { style, props, .. }, _) => {
                    paragraph::shown(named, style.as_deref(), props).metrics()
                }
                (_, Some((style, props))) => {
                    paragraph::shown(named, style.as_deref(), &props).metrics()
                }
                _ => match borrowed_look(block, index) {
                    Some((style, props)) => paragraph::shown(named, style, props).metrics(),
                    None => CharStyle::default().metrics(),
                },
            };
            metrics.mid_word = last.is_some_and(|c| !c.is_whitespace());
            last = run.text().chars().next_back().or(last);
            metrics
        })
        .collect()
}

/// The look a run with none of its own — a tab, a field kept as its text — is set in: the
/// nearest text run's, the one after it first, as a tab opening a span takes the span's font
/// (`doc/odt-format.md` §5c fact 74). `None` in a paragraph with no text run.
fn borrowed_look(block: &Block, index: usize) -> Option<(Option<&str>, &CharStyle)> {
    fn look(run: &Run) -> Option<(Option<&str>, &CharStyle)> {
        match run {
            Run::Text { style, props, .. } => Some((style.as_deref(), props)),
            _ => None,
        }
    }
    // From the run itself, which has no look of its own.
    let after = block
        .runs
        .get(index..)
        .and_then(|after| after.iter().find_map(look));
    after.or_else(|| block.runs.get(..index)?.iter().rev().find_map(look))
}

/// A note's citation where it is cited: its class's configured character style, or raised to
/// 58% where none is configured or the style is not declared, as LibreOffice sets it
/// (`doc/odt-format.md` §5c fact 67). `None` for any other run.
fn citation(run: &Run, doc: &model::Document) -> Option<(Option<String>, CharStyle)> {
    let Run::Note(note) = run else {
        return None;
    };
    let citations = if note.endnote {
        &doc.note_look.endnote
    } else {
        &doc.note_look.footnote
    };
    Some(match &citations.body {
        Some(style) if doc.char_styles.contains_key(style) => {
            (Some(style.clone()), CharStyle::default())
        }
        _ => (
            None,
            CharStyle {
                text_position: Some("super 58%".into()),
                ..CharStyle::default()
            },
        ),
    })
}

/// Break one block into lines: runs become [`layout::Fragment`]s, one per run, so caret offsets
/// and layout offsets are the same numbers (a bookmark is an empty fragment). Each run measures
/// with what it looks like — its named character style under its direct formatting
/// ([`paragraph::shown`]) — so a bold word is measured bold.
fn lay_out(block: &Block, width: f32, metrics: &dyn Metrics, doc: &model::Document) -> Layout {
    lay_out_set(block, width, metrics, &layout::Setting::default(), doc)
}

/// How the file showed a picture of `block` (`doc/odt-format.md` §5c facts 63, 64 and 66). In
/// a block an edit made — split off, joined — the look its picture had wherever it was read,
/// when that is one look.
fn look<'a>(block: &Block, run: &Run, doc: &'a model::Document) -> Option<&'a picture::Look> {
    let source = doc.source.as_deref()?;
    if source.looks.is_empty() {
        return None;
    }
    let key = odf::source::image_key(run)?;
    let mut read = source.looks.iter().filter(|(_, k, _)| *k == key);
    if let Some((_, _, look)) = read.clone().find(|(id, _, _)| *id == block.id) {
        return Some(look);
    }
    let (_, _, look) = read.next()?;
    read.all(|(_, _, other)| other == look).then_some(look)
}

/// How a picture set as a character sits in its line ([`ImageView::seat`]).
fn seat(block: &Block, run: &Run, doc: &model::Document) -> Option<picture::Seat> {
    let Run::Image { anchor, .. } = run else {
        return None;
    };
    if anchor.as_deref() != Some("as-char") {
        return None;
    }
    let seat = look(block, run, doc).map_or_default(|look| look.seat);
    (seat != picture::Seat::Unmeasured).then_some(seat)
}

/// Where a picture floats.
fn floating(block: &Block, run: &Run, doc: &model::Document) -> Option<picture::Floating> {
    look(block, run, doc)?.floating.clone()
}

/// The characters a run is laid out as: its own, but a picture the text runs through takes its
/// place and no room ([`layout::ZERO_WIDTH_SPACE`]).
fn laid_out<'a>(block: &Block, run: &'a Run, doc: &model::Document) -> &'a str {
    const NO_ROOM: &str = "\u{200B}";
    match floating(block, run, doc) {
        Some(_) => NO_ROOM,
        None => run.text(),
    }
}

fn lay_out_set(
    block: &Block,
    width: f32,
    metrics: &dyn Metrics,
    setting: &layout::Setting,
    doc: &model::Document,
) -> Layout {
    let default = grind_core::style::TextStyle::default();
    let styles = measured(block, doc);
    let mut fragments: Vec<layout::Fragment<'_>> = block
        .runs
        .iter()
        .zip(&styles)
        .map(|(run, style)| layout::Fragment {
            text: laid_out(block, run, doc),
            style,
        })
        .collect();
    // An empty paragraph is still one line tall, and `wrap` takes its height from its fragments,
    // so it gets an empty one to ask about.
    if fragments.is_empty() {
        fragments.push(layout::Fragment {
            text: "",
            style: &default,
        });
    }
    layout::wrap_set(&fragments, width, metrics, setting)
}

/// The formatting of every run `start..end` touches, in order. An empty range reports one: the run
/// at the caret, preferring the left, as [`caret_formatting`] decides.
fn spanned(block: &Block, start: usize, end: usize) -> Vec<CharStyle> {
    if start == end {
        // Cut at the caret and ask what `insert_text` asks, through the same primitive, so the
        // toolbar never disagrees with the next keystroke.
        let (head, tail) = model::split_runs(&block.runs, start);
        let (_, props, _) = caret_formatting(&head, &tail);
        return vec![props];
    }
    let mut out = Vec::new();
    let mut at = 0usize;
    for run in &block.runs {
        let len = run.len();
        if let Some(props) = run.props()
            && at < end
            && at + len > start
        {
            out.push(props.clone());
        }
        at += len;
    }
    out
}

/// This block's runs with `start..end` restyled, or `None` when nothing changes:
/// [`model::split_runs`] at both ends, the middle rewritten, so a run half inside the span is
/// split.
fn restyled(block: &Block, start: usize, end: usize, style: &CharStyle) -> Option<Vec<Run>> {
    let len = block.len();
    let (start, end) = (start.min(len), end.min(len));
    if start >= end {
        return None;
    }
    let (head, rest) = model::split_runs(&block.runs, start);
    let (mut middle, tail) = model::split_runs(&rest, end - start);
    if middle.iter().all(|run| {
        run.props()
            .is_none_or(|props| *props == style.carrying(props))
    }) {
        return None;
    }
    for run in &mut middle {
        if let Run::Text { props, .. } = run {
            *props = style.carrying(props);
        }
    }
    let mut runs = head;
    runs.extend(middle);
    runs.extend(tail);
    model::coalesce(&mut runs);
    Some(runs)
}

/// Where each bookmark in a block sits, in characters from its start ([`BlockView::marks`]),
/// counted as [`run_views`] and a [`Caret`] count.
fn marks(block: &Block) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut at = 0usize;
    for run in &block.runs {
        match run {
            Run::Bookmark { name } if app::contents::is_anchor(name) => {}
            Run::Bookmark { name } => out.push((at, name.clone())),
            _ => at += run.len(),
        }
    }
    out
}

/// One block's runs as a reader sees them. Bookmarks are dropped: they contribute no characters.
fn run_views(block: &Block, doc: &model::Document) -> Vec<RunView> {
    let named = &doc.char_styles;
    let mut out = Vec::new();
    let mut start = 0usize;
    for (index, run) in block.runs.iter().enumerate() {
        let len = run.len();
        if len == 0 {
            continue;
        }
        let (style, href) = match run {
            Run::Text { style, href, .. } => (style.clone(), href.clone()),
            _ => (None, None),
        };
        let image = match run {
            Run::Image {
                mime,
                data,
                width,
                height,
                title,
                description,
                ..
            } => Some(ImageView {
                mime: mime.clone(),
                data: data.clone(),
                width: width.clone(),
                height: height.clone(),
                title: title.clone(),
                description: description.clone(),
                floating: floating(block, run, doc),
                crop: look(block, run, doc).and_then(|look| look.crop.clone()),
                seat: seat(block, run, doc),
            }),
            _ => None,
        };
        let props = run.props().cloned().unwrap_or_default();
        let shown = match (citation(run, doc), run) {
            (Some((style, props)), _) => paragraph::shown(named, style.as_deref(), &props),
            (None, Run::Kept { .. } | Run::Note(_) | Run::Tab) => match borrowed_look(block, index)
            {
                Some((style, props)) => paragraph::shown(named, style, props),
                None => paragraph::shown(named, None, &props),
            },
            (None, _) => paragraph::shown(named, style.as_deref(), &props),
        };
        out.push(RunView {
            start,
            text: run.text().to_owned(),
            shown,
            props,
            style,
            href,
            image,
        });
        start += len;
    }
    out
}

/// Refuse what a Markdown document cannot write ([`Error::Unsayable`]), before anything changes.
fn sayable(state: &State, what: Option<&str>) -> Result<()> {
    match what {
        Some(what) if state.doc.markdown.is_some() => Err(Error::Unsayable {
            format: "Markdown",
            what: what.to_owned(),
        }),
        _ => Ok(()),
    }
}

/// A clone of one block, or an error naming the address a user typed.
/// The block at `index`, to edit: an index's generated entry is refused, as it is made from the
/// document rather than typed.
fn block_at(state: &State, index: usize) -> Result<Block> {
    let block = state
        .doc
        .block(index)
        .ok_or_else(|| Error::Refused(tr!("no block {address}", address = loc::format(index))))?;
    if block.generated.is_some() {
        return Err(Error::Refused(tr!(
            "{address} is an entry of a table of contents or an index, made from the document: edit the heading, then update the table",
            address = loc::format(index)
        )));
    }
    Ok(block.clone())
}

/// Whether the block at `index` is in a table every block of which is in `blocks`.
fn whole_table(doc: &Document, index: usize, blocks: &Range<usize>) -> bool {
    doc.table(index)
        .is_some_and(|table| blocks.start <= table.start && table.end <= blocks.end)
}

/// Whether the block at `index` is an index's generated entry, which a change over a range
/// passes by.
fn generated(state: &State, index: usize) -> bool {
    state
        .doc
        .block(index)
        .is_some_and(|block| block.generated.is_some())
}

/// What `grind-spell` chooses a language through: each method the inherent one, and
/// `spell::sample` for the guess.
impl grind_core::spell::Spelled for App {
    fn set_lexicon(&self, lexicon: Option<Arc<dyn spell::Lexicon>>) {
        App::set_lexicon(self, lexicon);
    }

    fn spelling_language(&self) -> Option<String> {
        App::spelling_language(self)
    }

    fn stated_language(&self) -> Option<String> {
        self.language()
    }

    fn sample(&self) -> Vec<String> {
        spell::sample(&self.state.read().unwrap().doc.blocks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::assert_matches;

    /// A flat text document with `body` as its `office:text` content.
    fn fodt(body: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document
  xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
  xmlns:xlink="http://www.w3.org/1999/xlink"
  office:mimetype="application/vnd.oasis.opendocument.text"
  office:version="1.4">
  <office:body><office:text>{body}</office:text></office:body>
</office:document>"#
        )
    }

    fn read(body: &str) -> Document {
        odf::read(fodt(body).as_bytes()).expect("the document parses")
    }

    fn plain_run(text: &str, props: &CharStyle) -> Run {
        Run::Text {
            text: text.to_owned(),
            style: None,
            props: props.clone(),
            href: None,
        }
    }

    /// A tab is set in the text after it, or before it at the end (`doc/odt-format.md` §5c fact
    /// 74), and a run carries on a word only after no space.
    #[test]
    fn counts_say_how_long_and_how_much_is_selected() {
        let counts = |words, characters| Counts {
            words,
            characters,
            ..Counts::default()
        };
        assert_eq!(counts(460, 900).length(), ["460 words", "2 min read"]);
        assert_eq!(counts(0, 0).length(), ["0 words"]);
        assert_eq!(counts(0, 0).selected(), None);
        assert_eq!(
            counts(0, 1).selected().as_deref(),
            Some("1 character selected")
        );
        assert_eq!(
            counts(12, 70).selected().as_deref(),
            Some("12 words selected")
        );
    }

    #[test]
    fn a_run_with_no_look_of_its_own_borrows_the_nearest() {
        let doc = read("<text:p/>");
        let mut bold = CharStyle::default();
        bold.set_bold(true);
        let italic = CharStyle {
            font_style: Some("italic".into()),
            ..CharStyle::default()
        };
        let block = Block {
            runs: vec![
                plain_run("ab", &bold),
                Run::Tab,
                plain_run("cd ", &italic),
                plain_run("ef", &bold),
                Run::Tab,
            ],
            ..doc.blocks[0].clone()
        };
        let shown = measured(&block, &doc);
        let looks: Vec<(bool, bool)> = shown
            .iter()
            .map(|s| (s.font_weight.is_some(), s.font_style.is_some()))
            .collect();
        let (b, i) = ((true, false), (false, true));
        assert_eq!(looks, [b, i, i, b, b]);
        let mid: Vec<bool> = shown.iter().map(|s| s.mid_word).collect();
        assert_eq!(mid, [false, true, false, false, true]);
    }

    /// A screen, the CLI and a terminal set every block alike: nothing a style would decide.
    #[test]
    fn uniform_faces_answer_nothing_a_style_would() {
        let faces = Uniform::new(10.0, &Fixed);
        assert_eq!(faces.breaks(0), None);
        assert_eq!(faces.columns("t"), None);
        assert_eq!(faces.kept(0), page::Kept::default());
        assert_eq!(faces.footnotes(0), []);
        assert!(faces.footnote_rule().abs() < f64::EPSILON);
        assert_eq!(faces.row_height("t", 0), None);
    }

    /// Fixed's measures, under a name that says they are the same each time.
    struct Kept;

    impl Metrics for Kept {
        fn advances(&self, text: &str, style: &grind_core::style::TextStyle, out: &mut Vec<f32>) {
            Fixed.advances(text, style, out);
        }
        fn line_height(&self, style: &grind_core::style::TextStyle) -> f32 {
            Fixed.line_height(style)
        }
        fn identity(&self) -> Option<u64> {
            Some(1)
        }
    }

    #[test]
    fn laid_out_paragraphs_are_kept_until_they_hold_more_than_the_ceiling() {
        let doc = read(
            "<text:p>one</text:p><text:p>three</text:p><text:p>fifteen</text:p><text:p>x</text:p>",
        );
        let layouts = std::sync::Mutex::new(Layouts::default());
        let lay = |index: usize| {
            let setting = layout::Setting::default();
            lay_out_kept(&doc.blocks[index], 0.0, &Kept, &setting, &doc, &layouts);
        };
        let held = || {
            let layouts = layouts.lock().unwrap();
            (layouts.made.len(), layouts.held)
        };
        lay(0);
        lay(1);
        assert_eq!(held(), (2, 4 + 6), "each holds its characters and one");
        lay(1);
        assert_eq!(held(), (2, 10), "asked again, kept");
        layouts.lock().unwrap().held = Layouts::CEILING;
        lay(2);
        assert_eq!(
            held(),
            (3, Layouts::CEILING + 8),
            "at the ceiling, still kept"
        );
        lay(3);
        assert_eq!(held(), (1, 2), "past it, all dropped first");
    }

    /// Raised to 58% unless the note class names a character style the file declares
    /// (`doc/odt-format.md` §5c fact 67).
    #[test]
    fn a_citation_is_raised_unless_its_style_is_declared() {
        let mut doc = read(
            r#"<text:p>a<text:note text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>n</text:p></text:note-body></text:note></text:p>"#,
        );
        let block = doc.blocks[0].clone();
        let raised = |doc: &Document| {
            let shown = measured(&block, doc);
            shown[1].text_position.clone()
        };
        assert_eq!(raised(&doc).as_deref(), Some("super 58%"));
        doc.note_look.footnote.body = Some("Cite".into());
        assert_eq!(raised(&doc).as_deref(), Some("super 58%"), "not declared");
        doc.char_styles
            .insert("Cite".into(), paragraph::NamedChar::default());
        assert_eq!(raised(&doc), None);
    }

    fn image_run(mime: &str) -> RunView {
        RunView {
            start: 0,
            text: "\u{fffc}".to_owned(),
            props: CharStyle::default(),
            shown: CharStyle::default(),
            style: None,
            href: None,
            image: Some(ImageView {
                mime: mime.to_owned(),
                data: Vec::new(),
                width: None,
                height: None,
                title: None,
                description: None,
                floating: None,
                crop: None,
                seat: None,
            }),
        }
    }

    fn text_run(start: usize, text: &str) -> RunView {
        RunView {
            start,
            text: text.to_owned(),
            props: CharStyle::default(),
            shown: CharStyle::default(),
            style: None,
            href: None,
            image: None,
        }
    }

    fn block(runs: Vec<RunView>) -> BlockView {
        BlockView {
            index: 0,
            id: BlockId(0),
            kind: BlockKind::Paragraph,
            style: None,
            text: runs.iter().map(|run| run.text.as_str()).collect(),
            runs,
            styled: false,
            marks: Vec::new(),
            cell: None,
            generated: false,
            label: None,
            list: None,
        }
    }

    #[test]
    fn a_lone_image_run_is_a_picture_with_no_caption() {
        let view = block(vec![image_run("image/png")]);
        let (image, caption) = picture_of(&view).expect("reads as a picture");
        assert_eq!(image.mime, "image/png");
        assert_eq!(caption, None);
    }

    #[test]
    fn an_image_then_text_is_a_picture_with_a_caption() {
        let view = block(vec![image_run("image/png"), text_run(1, "A caption")]);
        let (_, caption) = picture_of(&view).expect("reads as a picture");
        assert_eq!(caption, Some("A caption"));
    }

    /// A caption holding a field — Writer's `Figure 3:` numbering — is several runs, and all of
    /// them are the caption.
    #[test]
    fn an_image_then_several_runs_is_a_picture_with_all_of_them_as_its_caption() {
        let view = block(vec![
            image_run("image/png"),
            text_run(1, "Figure "),
            text_run(8, "3"),
            text_run(9, ": Calc"),
        ]);
        let (_, caption) = picture_of(&view).expect("reads as a picture");
        assert_eq!(caption, Some("Figure 3: Calc"));
    }

    #[test]
    fn text_before_the_image_is_not_a_picture() {
        let view = block(vec![text_run(0, "Some words "), image_run("image/png")]);
        assert_eq!(
            picture_of(&view),
            None,
            "an image mid-sentence is not a figure"
        );
    }

    #[test]
    fn a_second_image_is_not_a_caption() {
        let view = block(vec![image_run("image/png"), image_run("image/png")]);
        assert_eq!(picture_of(&view), None);
    }

    #[test]
    fn paragraphs_and_headings_come_back_in_order() {
        let doc = read(
            r#"<text:h text:outline-level="1">Title</text:h>
               <text:p>First.</text:p>
               <text:p>Second.</text:p>"#,
        );
        assert_eq!(doc.blocks.len(), 3);
        assert_eq!(doc.blocks[0].outline_level(), Some(1));
        assert_eq!(doc.blocks[0].text(), "Title");
        assert_eq!(doc.blocks[1].text(), "First.");
        assert_eq!(doc.text(), "Title\nFirst.\nSecond.");
    }

    #[test]
    fn text_s_is_expanded_because_xml_would_otherwise_lose_the_spaces() {
        // rng:8408 — ODF's run-length encoding of spaces.
        let doc = read(r#"<text:p>a<text:s text:c="4"/>b<text:s/>c</text:p>"#);
        assert_eq!(doc.blocks[0].text(), "a    b c");
    }

    #[test]
    fn a_repeat_count_is_clamped_rather_than_believed() {
        // §9: four billion spaces is a memory-exhaustion vector, not an intent.
        let doc = read(r#"<text:p><text:s text:c="4000000000"/></text:p>"#);
        assert!(doc.blocks[0].len() <= 4096);
    }

    #[test]
    fn nested_spans_compose_their_style_names() {
        // doc/text-core.md: the model is flat, so reading composes the stack down each branch.
        let doc = read(
            r#"<text:p>plain <text:span text:style-name="B">bold \
<text:span text:style-name="I">both</text:span></text:span></text:p>"#,
        );
        let runs = &doc.blocks[0].runs;
        let styled: Vec<_> = runs
            .iter()
            .filter_map(|r| match r {
                Run::Text { text, style, .. } => Some((text.as_str(), style.as_deref())),
                _ => None,
            })
            .collect();
        assert_eq!(styled[0].1, None, "text outside any span carries no style");
        assert_eq!(styled[1].1, Some("B"));
        assert_eq!(styled[2].1, Some("B I"), "outermost first, both kept");
    }

    #[test]
    fn a_list_flattens_into_blocks_that_know_their_depth() {
        let doc = read(
            r"<text:list><text:list-item><text:p>one</text:p></text:list-item>
                 <text:list-item><text:p>two</text:p>
                   <text:list><text:list-item><text:p>two a</text:p></text:list-item></text:list>
                 </text:list-item></text:list>",
        );
        let kinds: Vec<_> = doc.blocks.iter().map(|b| b.kind.clone()).collect();
        assert_eq!(
            kinds,
            vec![
                BlockKind::bullet(1),
                BlockKind::bullet(1),
                BlockKind::bullet(2),
            ]
        );
        assert_eq!(doc.blocks[2].text(), "two a");
    }

    #[test]
    fn tabs_and_breaks_are_elements_rather_than_characters() {
        let doc = read(r"<text:p>a<text:tab/>b<text:line-break/>c</text:p>");
        assert_matches!(doc.blocks[0].runs[1], Run::Tab);
        assert_eq!(doc.blocks[0].text(), "a\tb\nc");
    }

    #[test]
    fn a_hyperlink_carries_its_target_onto_the_text_inside_it() {
        let doc = read(r#"<text:p>see <text:a xlink:href="https://x/">here</text:a>.</text:p>"#);
        let hrefs: Vec<_> = doc.blocks[0]
            .runs
            .iter()
            .filter_map(|r| match r {
                Run::Text { text, href, .. } => Some((text.as_str(), href.as_deref())),
                _ => None,
            })
            .collect();
        assert_eq!(hrefs[0], ("see ", None));
        assert_eq!(hrefs[1], ("here", Some("https://x/")));
        assert_eq!(hrefs[2], (".", None), "the href closes with the element");
    }

    #[test]
    fn a_bookmark_is_indexed_and_contributes_no_text() {
        let doc = read(r#"<text:p><text:bookmark text:name="intro"/>Hello</text:p>"#);
        assert_eq!(doc.blocks[0].text(), "Hello");
        assert_eq!(doc.bookmarks.get("intro"), Some(&doc.blocks[0].id));
    }

    #[test]
    fn everything_outside_the_scope_line_is_inert_rather_than_an_error() {
        // §8's design in a second document type: none of these cost reader code, and the
        // paragraphs around them still read.
        let doc = read(
            r#"<text:p>before</text:p>
               <text:section text:name="s"><text:p>inside a section</text:p></text:section>
               <text:table-of-content><text:index-body><text:p>TOC</text:p></text:index-body></text:table-of-content>
               <text:bibliography/>
               <office:annotation><text:p>a comment</text:p></office:annotation>
               <text:p>after</text:p>"#,
        );
        // A section's text and a table of contents' generated entries are read (sections are
        // the document's own text; an index's entries are shown, never written); a comment and
        // an empty bibliography are still inert.
        assert_eq!(
            doc.text(),
            "before\ninside a section\nTOC\nafter",
            "an unrecognised subtree is swallowed whole, contents included"
        );
    }

    #[test]
    fn an_unbounded_outline_level_loads_because_the_schema_permits_one() {
        // rng:6867 — positiveInteger, no ceiling. Tolerance on the way in (R5).
        let doc = read(r#"<text:h text:outline-level="9">deep</text:h>"#);
        assert_eq!(doc.blocks[0].outline_level(), Some(9));
        // A heading that says it is a heading is one, whatever else it fails to say.
        let doc = read(r"<text:h>no level</text:h>");
        assert_eq!(doc.blocks[0].outline_level(), Some(1));
    }

    #[test]
    fn the_prefix_carries_no_meaning() {
        // §8.1: dispatch is on the URI, so different prefixes read the same.
        let odd = r#"<?xml version="1.0" encoding="UTF-8"?>
<ns0:document xmlns:ns0="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:zz="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  ns0:mimetype="application/vnd.oasis.opendocument.text">
  <ns0:body><ns0:text><zz:p>hello</zz:p></ns0:text></ns0:body>
</ns0:document>"#;
        let doc = odf::read(odd.as_bytes()).expect("parses");
        assert_eq!(doc.text(), "hello");
    }

    #[test]
    fn a_spreadsheet_is_refused_rather_than_read_as_an_empty_document() {
        let ods = br#"<?xml version="1.0"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  office:mimetype="application/vnd.oasis.opendocument.spreadsheet"/>"#;
        let err = open_bytes("book.ods", ods).expect_err("not a text document");
        assert!(
            err.to_string().contains("grind sheet"),
            "the error names the app that does open it: {err}"
        );
    }

    /// §5c facts 63 and 65: a picture the text runs through is not a figure, in the body or in
    /// a table cell.
    #[test]
    fn a_picture_the_text_runs_through_is_no_figure_in_the_body_or_a_cell() {
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";
        let frame = format!(
            r#"<draw:frame draw:style-name="fr" text:anchor-type="paragraph" svg:x="1cm" svg:y="-1cm" svg:width="4cm" svg:height="2cm"><draw:image><office:binary-data>{png}</office:binary-data></draw:image></draw:frame>"#
        );
        let bytes = format!(
            r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" office:mimetype="application/vnd.oasis.opendocument.text">
            <office:automatic-styles>
              <style:style style:name="fr" style:family="graphic"><style:graphic-properties style:wrap="run-through" style:horizontal-pos="from-left" style:horizontal-rel="paragraph" style:vertical-pos="from-top" style:vertical-rel="paragraph"/></style:style>
            </office:automatic-styles>
            <office:body><office:text>
              <text:p>{frame}</text:p>
              <table:table><table:table-column/><table:table-row><table:table-cell><text:p>{frame}</text:p></table:table-cell></table:table-row></table:table>
            </office:text></office:body></office:document>"#
        );
        let app = App::new();
        app.open_bytes("float.fodt", bytes.as_bytes()).unwrap();
        let viewport = app.get_viewport(0..app.block_count());
        let floating = |index: usize| {
            let view = viewport.get(index).expect("a block");
            let image = view.runs[0].image.as_ref().expect("a picture");
            (image.floating.clone(), picture_of(view).is_some())
        };
        let (body, figure) = floating(0);
        let body = body.expect("the body's floats");
        assert_eq!(
            body.across,
            ("from-left".into(), "paragraph".into(), Some("1cm".into()))
        );
        assert_eq!(body.down.2.as_deref(), Some("-1cm"));
        assert!(!figure, "laid out as its paragraph, not as a picture block");
        let (cell, figure) = floating(1);
        assert_eq!(cell, Some(body), "in a table cell as well (§5c fact 65)");
        assert!(!figure);
    }

    /// §5c fact 64: a frame's graphic style cuts its picture, down the style's parents, in the
    /// body, in a table cell and in a header.
    #[test]
    fn a_frame_crops_its_picture_wherever_it_is() {
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";
        let frame = |style: &str| {
            format!(
                r#"<draw:frame draw:style-name="{style}" text:anchor-type="as-char" svg:width="4cm" svg:height="2cm"><draw:image><office:binary-data>{png}</office:binary-data></draw:image></draw:frame>"#
            )
        };
        let bytes = format!(
            r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" office:mimetype="application/vnd.oasis.opendocument.text">
            <office:styles>
              <style:style style:name="Cut" style:family="graphic"><style:graphic-properties fo:clip="rect(0cm, 1cm, 0cm, 1cm)"/></style:style>
            </office:styles>
            <office:automatic-styles>
              <style:style style:name="fr" style:family="graphic" style:parent-style-name="Cut"><style:graphic-properties style:wrap="none"/></style:style>
              <style:style style:name="whole" style:family="graphic"><style:graphic-properties fo:clip="rect(auto, 1cm, auto, 1cm)"/></style:style>
              <style:page-layout style:name="pm"/>
            </office:automatic-styles>
            <office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm"><style:header><text:p>{header}</text:p></style:header></style:master-page></office:master-styles>
            <office:body><office:text>
              <text:p>{body}</text:p>
              <table:table><table:table-column/><table:table-row><table:table-cell><text:p>{body}</text:p></table:table-cell></table:table-row></table:table>
              <text:p>{whole}</text:p>
            </office:text></office:body></office:document>"#,
            header = frame("Cut"),
            body = frame("fr"),
            whole = frame("whole"),
        );
        let app = App::new();
        app.open_bytes("crop.fodt", bytes.as_bytes()).unwrap();
        let viewport = app.get_viewport(0..app.block_count());
        let crop = |index: usize| {
            let view = viewport.get(index).expect("a block");
            view.runs[0].image.as_ref().expect("a picture").crop.clone()
        };
        let cut = picture::Crop::parse("rect(0cm, 1cm, 0cm, 1cm)");
        assert!(cut.is_some());
        assert_eq!(crop(0), cut);
        assert_eq!(crop(1), cut, "in a table cell too");
        assert_eq!(crop(2), None, "a rect with auto in it cuts nothing");
        let header = app.marginals().0.expect("a header");
        assert_eq!(header.paragraphs[0].pictures[0].crop, cut);
    }
}
