// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! CommonMark in and out. Not [`crate::markdown`], which is a typing notation (where `__` is
//! underline): this is a file format following CommonMark with GitHub's tables, strikethrough,
//! task lists and footnotes, so `__x__` is bold and underline has no spelling (`doc/markdown.md`).
//!
//! Reading is `pulldown-cmark`'s, mapped onto the block model. What the model cannot hold — raw
//! HTML, front matter, a rule, a footnote, a reference definition, a picture whose file is not
//! found — is carried as its source ([`SOURCE`]), shown as typed and written back verbatim. A block
//! quote is its paragraphs, unless the document is saved as Markdown, which keeps it ([`Source`]).
//! A fenced block is a run of [`PREFORMATTED`]
//! paragraphs, one per line, as typing three backticks makes.
//!
//! Writing is a fold over the model, and writes only what CommonMark can say: underline, colour,
//! highlight, size, bookmarks, picture sizes and table spans are dropped. A document read from
//! Markdown is written as the file's own bytes wherever its blocks are untouched ([`Source`]).
//!
//! An export is text plus files ([`Exported`]): each picture beside the Markdown, named for its
//! bytes, or with [`Pictures::Inline`] a `data:` URI inside it. Files are the default because
//! GitHub does not show `data:` URIs and base64 makes diffs unreadable. `![alt "long"]` carries
//! `svg:title` and `svg:desc`, so alternative text comes back.

use grind_core::{tr, tr_n};
use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::fmt::Write as _;
use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd};

use crate::markdown::{MONOSPACE, PREFORMATTED, SOURCE, is_preformatted, is_source};
use crate::model::{Block, BlockKind, Cell, Document, Run};
use crate::style::CharStyle;

mod source;
pub use source::Source;
use source::{Hints, Line, Spelling};

/// Whether a file name is a Markdown file — `.md`, `.markdown` or `.mdown`, in any case. Plain
/// text has no signature, so this is asked only after the bytes said they are not ODF.
#[must_use]
pub fn is_markdown_name(name: &str) -> bool {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    matches!(
        file.rsplit_once('.').map(|(stem, ext)| (stem.is_empty(), ext.to_ascii_lowercase())),
        Some((false, ext)) if matches!(ext.as_str(), "md" | "markdown" | "mdown")
    )
}

/// A Markdown file as a document of its own, its pictures found through `resolve` ([`beside`] for
/// a file on disk, [`nowhere`] otherwise). Saving it writes Markdown ([`crate::App::save_file`]).
pub fn read(bytes: &[u8], resolve: &Resolve<'_>) -> crate::Result<Document> {
    let bom = bytes.starts_with(b"\xEF\xBB\xBF");
    let text = std::str::from_utf8(bytes.trim_prefix(b"\xEF\xBB\xBF")).map_err(|_| {
        crate::Error::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "not UTF-8",
        ))
    })?;
    let mut doc = document(text, resolve);
    if let Some(source) = &mut doc.markdown {
        source.bom = bom;
    }
    Ok(doc)
}

/// A whole document read from markdown, carrying its [`Source`]. Never empty: a document keeps
/// one paragraph.
pub fn document(markdown: &str, resolve: &Resolve<'_>) -> Document {
    let mut doc = Document::empty();
    let (blocks, source) = read_blocks(markdown, &mut doc, resolve);
    doc.blocks = blocks;
    if doc.blocks.is_empty() {
        let id = doc.next_id();
        doc.blocks.push(Block::new(id, BlockKind::Paragraph));
    }
    doc.markdown = Some(Box::new(source));
    doc
}

fn options() -> Options {
    Options::from_iter([
        Options::ENABLE_TABLES,
        Options::ENABLE_STRIKETHROUGH,
        Options::ENABLE_TASKLISTS,
        Options::ENABLE_FOOTNOTES,
        Options::ENABLE_YAML_STYLE_METADATA_BLOCKS,
    ])
}

/// Markdown as blocks. `doc` mints their ids and names their tables and is otherwise untouched, so
/// this serves a new document and an import alike. A picture comes in from a `data:` URI, or when
/// `resolve` returns the bytes of the (percent-decoded) path; otherwise it is its source.
pub fn parse(markdown: &str, doc: &mut Document, resolve: &Resolve<'_>) -> Vec<Block> {
    read_blocks(markdown, doc, resolve).0
}

fn read_blocks(markdown: &str, doc: &mut Document, resolve: &Resolve<'_>) -> (Vec<Block>, Source) {
    let taken = crate::table_names(doc);
    let mut reader = Reader {
        src: markdown,
        doc,
        resolve,
        image: None,
        out: Vec::new(),
        lines: Vec::new(),
        open: None,
        pending: None,
        marker: None,
        lists: Vec::new(),
        list_from: 0,
        number: None,
        quotes: 0,
        bold: 0,
        italic: 0,
        strike: 0,
        href: Vec::new(),
        code: false,
        html: None,
        skip: None,
        table: None,
        taken,
        nest: 0,
        at: 0,
        item_start: None,
        start: 0,
        end: 0,
        units: Vec::new(),
        unit: None,
        hints: std::collections::HashMap::new(),
        habits: Habits::default(),
    };
    for (event, range) in Parser::new_ext(markdown, options()).into_offset_iter() {
        reader.event(event, range);
    }
    reader.flush();
    reader.finish()
}

struct TableState {
    name: String,
    next_row: u32,
    row: u32,
    column: u32,
    head: bool,
}

/// Where an import's pictures come from: a path as the markdown spelled it, decoded, to bytes.
pub type Resolve<'r> = dyn Fn(&str) -> Option<Vec<u8>> + 'r;

/// The resolver that has no files: only a `data:` URI comes in.
#[must_use]
pub fn nowhere(_: &str) -> Option<Vec<u8>> {
    None
}

/// The resolver for a Markdown file at `markdown`: a relative path is read from beside it, and an
/// absolute path or a URL is not read at all.
pub fn beside(markdown: &std::path::Path) -> impl Fn(&str) -> Option<Vec<u8>> + use<> {
    let dir = markdown
        .parent()
        .map_or_default(std::path::Path::to_path_buf);
    move |target: &str| {
        let relative = std::path::Path::new(target);
        if target.contains(':') || relative.is_absolute() || target.starts_with(['/', '\\']) {
            return None;
        }
        std::fs::read(dir.join(relative)).ok()
    }
}

/// How the Markdown file at `markdown` names the file at `picture`, when it is in the same
/// directory or below it: what [`beside`] reads back. `None` for a file anywhere else.
pub(crate) fn link_to(markdown: &std::path::Path, picture: &std::path::Path) -> Option<String> {
    use std::path::{Component, Path};
    let below = |dir: &Path, picture: &Path| {
        let mut parts = Vec::new();
        for part in picture.strip_prefix(dir).ok()?.components() {
            let Component::Normal(part) = part else {
                return None;
            };
            // `beside` takes a colon for an address, and a backslash is a separator on Windows.
            parts.push(part.to_str().filter(|part| !part.contains([':', '\\']))?);
        }
        Some(parts.join("/"))
    };
    let parent = |path: &Path| path.parent().map(Path::to_path_buf);
    let dir = parent(markdown)?;
    let path = below(&dir, picture).or_else(|| {
        let real = |dir: &Path| {
            let empty = dir.as_os_str().is_empty();
            std::fs::canonicalize(if empty { Path::new(".") } else { dir }).ok()
        };
        let picture = real(&parent(picture)?)?.join(picture.file_name()?);
        below(&real(&dir)?, &picture)
    })?;
    Some(
        path.replace('%', "%25")
            .replace(' ', "%20")
            .replace('#', "%23")
            .replace('?', "%3F"),
    )
}

/// A picture being read: where it points, the long text, the alt text as it arrives, and its
/// source.
struct PendingImage {
    url: String,
    title: String,
    alt: String,
    range: Range<usize>,
}

/// How the file spells what has more than one spelling, counted as it is read: `*` or `_`
/// emphasis, `**` or `__` strong, the bullet, and the width paragraphs are wrapped at.
#[derive(Default)]
struct Habits {
    italic: [usize; 2],
    bold: [usize; 2],
    bullets: [usize; 3],
    /// Each line a paragraph was wrapped after: its length, and the next line's first word's.
    cut: Vec<(usize, usize)>,
    spelling: Spelling,
}

struct Reader<'a> {
    src: &'a str,
    doc: &'a mut Document,
    resolve: &'a Resolve<'a>,
    image: Option<PendingImage>,
    out: Vec<Block>,
    /// Where each block of `out` sat in the file.
    lines: Vec<Line>,
    /// The block text is being added to.
    open: Option<(Block, Line)>,
    /// The kind the next paragraph takes — a list item's first block is the item itself — and
    /// the item's marker as the file spelled it.
    pending: Option<BlockKind>,
    marker: Option<String>,
    /// The lists open, innermost last: an ordered one's first number until its first item takes
    /// it, and whether it is ordered.
    lists: Vec<(Option<u32>, bool)>,
    /// Where in `out` the outermost list open starts.
    list_from: usize,
    /// The number the next item states for itself, the first of a list not starting at 1 or
    /// right after another.
    number: Option<u32>,
    quotes: u32,
    bold: u32,
    italic: u32,
    strike: u32,
    href: Vec<String>,
    code: bool,
    /// An HTML block's lines as they arrive.
    html: Option<String>,
    /// The depth of an element carried whole, its events ignored until it closes.
    skip: Option<u32>,
    table: Option<TableState>,
    taken: BTreeSet<String>,
    /// How many elements are open, so the end of one carried whole is known.
    nest: u32,
    /// Where the event being read starts in the file.
    at: usize,
    /// Where the list item about to open starts: its marker.
    item_start: Option<usize>,
    /// The bytes the open block has been read from so far.
    start: usize,
    end: usize,
    /// The bytes each block of `out` was read from: its own lines, or all of a table's, a
    /// fence's or a stretch of carried source, which are written back together.
    units: Vec<Range<usize>>,
    /// The table, fence or carried source being read.
    unit: Option<Range<usize>>,
    /// How each fence and table spelled itself, by where its lines start.
    hints: std::collections::HashMap<usize, Hints>,
    habits: Habits,
}

impl Reader<'_> {
    fn event(&mut self, event: Event, range: Range<usize>) {
        match &event {
            Event::Start(_) => self.nest += 1,
            Event::End(_) => self.nest = self.nest.saturating_sub(1),
            _ => {}
        }
        self.at = range.start;
        // What the open block reaches to: its text and its closing markers, never a container
        // around it or a block after it.
        let container = matches!(
            &event,
            Event::Start(_)
                | Event::End(
                    TagEnd::Item
                        | TagEnd::List(_)
                        | TagEnd::BlockQuote(_)
                        | TagEnd::Table
                        | TagEnd::TableHead
                        | TagEnd::TableRow
                        | TagEnd::CodeBlock
                        | TagEnd::HtmlBlock
                        | TagEnd::FootnoteDefinition
                        | TagEnd::MetadataBlock(_)
                )
        ) && !matches!(
            &event,
            Event::Start(
                Tag::Emphasis
                    | Tag::Strong
                    | Tag::Strikethrough
                    | Tag::Link { .. }
                    | Tag::Image { .. }
            )
        );
        if !container {
            self.end = self.end.max(range.end);
        }
        let end = range.end;
        if let Some(depth) = self.skip {
            if matches!(event, Event::End(_)) && self.nest < depth {
                self.skip = None;
                let text = self.src[range.clone()].to_owned();
                self.opaque(&text, range);
            }
        } else if self.image.is_some() {
            self.in_image(event);
        } else {
            self.dispatch(event, range);
        }
        // And the block this event opened, a tight list item's text.
        if !container {
            self.end = self.end.max(end);
        }
    }

    fn in_image(&mut self, event: Event) {
        if let Some(image) = &mut self.image {
            match event {
                Event::Text(text) | Event::Code(text) => image.alt.push_str(&text),
                Event::SoftBreak | Event::HardBreak => image.alt.push(' '),
                Event::End(TagEnd::Image) => self.picture(),
                _ => {}
            }
        }
    }

    fn dispatch(&mut self, event: Event, range: Range<usize>) {
        match event {
            Event::Start(tag) => self.start(tag, range),
            Event::End(tag) => self.end(tag, range),
            Event::Text(text) if self.code => self.code_text(&text),
            Event::Text(text) => self.run(&text, false),
            Event::Code(text) => self.run(&text, true),
            Event::Html(text) => {
                if let Some(html) = &mut self.html {
                    html.push_str(&text);
                }
            }
            // The one way a cell, which is a line of the file, has to hold several.
            Event::InlineHtml(tag) if self.table.is_some() && is_line_break(&tag) => {
                self.ensure();
                if let Some((block, _)) = &mut self.open {
                    block.runs.push(Run::Break);
                }
            }
            Event::InlineHtml(_) | Event::FootnoteReference(_) => {
                let src = self.src;
                self.source_run(&src[range]);
            }
            Event::TaskListMarker(_) => {
                self.source_run(&format!("{} ", &self.src[range]));
            }
            Event::Rule => {
                let text = self.src[range.clone()].trim().to_owned();
                self.opaque(&text, range);
            }
            Event::SoftBreak => self.run(" ", false),
            Event::HardBreak => {
                self.ensure();
                if let Some((block, _)) = &mut self.open {
                    block.runs.push(Run::Break);
                }
            }
            // Math is not switched on.
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag, range: Range<usize>) {
        match tag {
            Tag::Paragraph => {
                self.flush();
                let later = self.pending.is_none().then(|| self.lists.last()).flatten();
                let later = later.map(|(_, numbered)| BlockKind::ListItem {
                    depth: self.lists.len() as u32,
                    numbered: *numbered,
                });
                self.begin(BlockKind::Paragraph);
                if let (Some(later), Some((block, line))) = (later, &mut self.open) {
                    block.kind = later.clone();
                    line.later = Some(later);
                }
                // A line that ends without a hard break may have been cut where the width ran out.
                let lines: Vec<&str> = self.src[range].trim_end().lines().collect();
                for pair in lines.windows(2) {
                    let line = pair[0].trim_start();
                    if line.ends_with('\\') || line.ends_with("  ") {
                        continue;
                    }
                    let next = pair[1]
                        .trim_start_matches(|c: char| c == '>' || c.is_whitespace())
                        .split_whitespace()
                        .next()
                        .unwrap_or_default();
                    self.habits
                        .cut
                        .push((line.chars().count(), next.chars().count()));
                }
            }
            Tag::Heading { level, .. } => {
                self.flush();
                self.pending = None;
                self.begin(BlockKind::Heading {
                    level: match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        HeadingLevel::H4 => 4,
                        HeadingLevel::H5 => 5,
                        HeadingLevel::H6 => 6,
                    },
                });
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.quotes += 1;
            }
            Tag::List(first) => {
                self.flush();
                self.empty_item();
                if self.lists.is_empty() {
                    self.list_from = self.out.len();
                }
                let start = first.map(|n| u32::try_from(n).unwrap_or(u32::MAX));
                self.lists.push((start, first.is_some()));
            }
            Tag::Item => {
                self.flush();
                let depth = self.lists.len() as u32;
                let (start, numbered) = self
                    .lists
                    .last_mut()
                    .map_or((None, false), |(start, numbered)| (start.take(), *numbered));
                let kind = BlockKind::ListItem { depth, numbered };
                // Right after a list of its kind, or after one in the same item around both.
                let follows = self.out.last().is_some_and(|last| last.kind == kind)
                    || self.out[self.list_from..]
                        .iter()
                        .zip(&self.lines[self.list_from..])
                        .rev()
                        .take_while(|(block, line)| {
                            let around = matches!(
                                block.kind,
                                BlockKind::ListItem { depth: d, .. } if d < depth
                            );
                            !around || line.later.is_some()
                        })
                        .any(|(block, _)| block.kind == kind);
                self.number = start.filter(|&start| start != 1 || follows);
                self.pending = Some(kind);
                // An item standing further in than its list starts at the spaces before it.
                let item = &self.src[range.start..];
                let start = range.start + item.len() - item.trim_start_matches(' ').len();
                self.item_start = Some(start);
                let marker: String = self.src[start..]
                    .chars()
                    .take_while(|c| !c.is_whitespace())
                    .collect();
                if let Some(n) = ["-", "*", "+"].iter().position(|b| *b == marker) {
                    self.habits.bullets[n] += 1;
                }
                self.marker = Some(marker);
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                self.pending = None;
                self.code = true;
                self.unit = Some(range.clone());
                if let CodeBlockKind::Fenced(_) = kind {
                    let text = self.src[range.clone()].trim_end();
                    let opener = text.lines().next().unwrap_or("").trim_start();
                    // An unclosed fence ends in a line of its code, or in nothing.
                    let mark = opener.chars().next().unwrap_or('`');
                    let width = opener.chars().take_while(|c| *c == mark).count();
                    let closer = text
                        .lines()
                        .skip(1)
                        .last()
                        .map(str::trim)
                        .filter(|l| l.chars().all(|c| c == mark) && l.len() >= width)
                        .unwrap_or_default();
                    let at = line_start(self.src, range.start);
                    self.hints.entry(at).or_default().fence =
                        Some((opener.to_owned(), closer.to_owned()));
                }
            }
            Tag::HtmlBlock => self.html = Some(String::new()),
            Tag::MetadataBlock(_) | Tag::FootnoteDefinition(_) => self.skip = Some(self.nest),
            Tag::Table(_) => {
                self.flush();
                self.unit = Some(range.clone());
                let name = crate::unused_table_name(&self.taken);
                self.taken.insert(name.clone());
                self.table = Some(TableState {
                    name,
                    next_row: 0,
                    row: 0,
                    column: 0,
                    head: false,
                });
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(t) = &mut self.table {
                    t.row = t.next_row;
                    t.next_row += 1;
                    t.column = 0;
                    t.head = matches!(tag, Tag::TableHead);
                }
            }
            Tag::TableCell => {
                self.flush();
                self.begin(BlockKind::Paragraph);
                if let (Some(t), Some((block, _))) = (&self.table, &mut self.open) {
                    block.cell = Some(Cell::new(t.name.clone(), t.row, t.column));
                }
                if self.table.as_ref().is_some_and(|t| t.head) {
                    self.bold += 1;
                }
            }
            Tag::Strong => {
                self.bold += 1;
                self.habits.bold[usize::from(self.src[range].starts_with('_'))] += 1;
            }
            Tag::Emphasis => {
                self.italic += 1;
                self.habits.italic[usize::from(self.src[range].starts_with('_'))] += 1;
            }
            Tag::Strikethrough => self.strike += 1,
            Tag::Link {
                link_type,
                dest_url,
                id,
                ..
            } => {
                if matches!(
                    link_type,
                    LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut
                ) {
                    self.habits
                        .spelling
                        .references
                        .entry(dest_url.to_string())
                        .or_insert_with(|| id.into_string());
                }
                self.href.push(dest_url.into_string());
            }
            Tag::Image {
                dest_url, title, ..
            } => {
                self.image = Some(PendingImage {
                    url: dest_url.into_string(),
                    title: title.into_string(),
                    alt: String::new(),
                    range,
                });
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd, range: Range<usize>) {
        match tag {
            TagEnd::Paragraph | TagEnd::Heading(_) => self.flush(),
            TagEnd::Item => {
                self.flush();
                self.empty_item();
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quotes = self.quotes.saturating_sub(1);
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
                if self.lists.is_empty() {
                    self.count_on();
                }
            }
            TagEnd::CodeBlock => {
                self.code = false;
                self.unit = None;
            }
            TagEnd::HtmlBlock => {
                let html = self.html.take().unwrap_or_default();
                self.opaque(&html, range);
            }
            TagEnd::Table => {
                self.flush();
                self.table = None;
                self.unit = None;
            }
            TagEnd::TableHead => {
                let rest = &self.src[range.end..];
                let line = rest.lines().next().unwrap_or("").trim();
                if let Some(table) = &self.unit {
                    let at = line_start(self.src, table.start);
                    self.hints.entry(at).or_default().delimiter = Some(line.to_owned());
                }
            }
            TagEnd::TableCell => {
                if self.table.as_ref().is_some_and(|t| t.head) {
                    self.bold = self.bold.saturating_sub(1);
                }
                self.flush();
                if let Some(t) = &mut self.table {
                    t.column += 1;
                }
            }
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => {
                self.href.pop();
            }
            _ => {}
        }
    }

    /// Where a block starting at byte `at` sits in the file.
    fn line(&self, at: usize) -> Line {
        Line {
            quote: self.quotes,
            within: self.lists.len() as u32,
            marker: None,
            column: Some(column(self.src, at, self.quotes)),
            later: None,
        }
    }

    /// Open a block of `kind`, unless a list item has claimed the first one.
    fn begin(&mut self, kind: BlockKind) {
        let mut start = self.at;
        let mut marker = None;
        let kind = match (&kind, self.pending.take()) {
            (BlockKind::Paragraph, Some(item)) => {
                marker = self.marker.take();
                start = self.item_start.take().unwrap_or(start);
                item
            }
            _ => kind,
        };
        let mut line = self.line(start);
        line.marker = marker;
        self.start = start;
        self.end = start;
        let id = self.doc.next_id();
        if let (BlockKind::ListItem { .. }, Some(start)) = (&kind, self.number.take()) {
            let mark = crate::numbering::ListMark {
                start: Some(start),
                first: true,
                ..crate::numbering::ListMark::default()
            };
            self.doc.list_marks.insert(id, mark);
        }
        self.open = Some((Block::new(id, kind), line));
    }

    /// The outermost list just closed is one numbering, whatever stands between its items: a code
    /// block or a table inside an item is a block of its own here, and would end it. An item's
    /// later paragraphs are its own.
    fn count_on(&mut self) {
        let item = |block: &Block| matches!(block.kind, BlockKind::ListItem { .. });
        let (list, lines) = (&self.out[self.list_from..], &self.lines[self.list_from..]);
        let parted = list
            .iter()
            .position(|block| !item(block))
            .is_some_and(|at| list[at..].iter().any(item));
        if !parted && lines.iter().all(|line| line.later.is_none()) {
            return;
        }
        let marks = &mut self.doc.list_marks;
        let chain = marks.values().map(|mark| mark.chain).max().unwrap_or(0) + 1;
        for (block, line) in list.iter().zip(lines) {
            if let BlockKind::ListItem { depth, numbered } = block.kind {
                let mark = marks.entry(block.id).or_default();
                mark.style = Some(crate::numbering::ours(numbered).0.to_owned());
                mark.chain = chain;
                mark.first = line.later.is_none();
                mark.depth = depth;
            }
        }
    }

    /// The item just opened, when nothing of its own came before its end or a list inside it: its
    /// marker is all it was read from.
    fn empty_item(&mut self) {
        if self.pending.is_some() {
            let marker = self.marker.as_ref().map_or(0, String::len);
            self.begin(BlockKind::Paragraph);
            self.end = self.start + marker;
            self.flush();
        }
    }

    /// Text outside any paragraph — a tight list item's own.
    fn ensure(&mut self) {
        if self.open.is_none() {
            self.begin(BlockKind::Paragraph);
        }
    }

    fn flush(&mut self) {
        if let Some((mut block, mut line)) = self.open.take() {
            crate::model::coalesce(&mut block.runs);
            // A table's cells stand where the table does.
            if let Some(table) = &self.unit {
                line.column = Some(column(self.src, table.start, self.quotes));
            }
            let unit = self.unit.clone().unwrap_or(self.start..self.end);
            self.push(block, line, unit);
        }
    }

    /// Keep a block, with where it sat and the bytes it came from — whole lines, without the
    /// blank ones after.
    fn push(&mut self, block: Block, line: Line, unit: Range<usize>) {
        let start = line_start(self.src, unit.start);
        let end = unit.start
            + self.src[unit.start..unit.end.max(unit.start)]
                .trim_end()
                .len();
        self.out.push(block);
        self.lines.push(line);
        self.units.push(start..end.max(start));
    }

    fn run(&mut self, text: &str, code: bool) {
        self.ensure();
        let mut props = CharStyle::default();
        if self.bold > 0 {
            props.set_bold(true);
        }
        if self.italic > 0 {
            props.set_italic(true);
        }
        if self.strike > 0 {
            props.set_struck(true);
        }
        if code {
            props.font_family = Some(MONOSPACE.to_owned());
        }
        let href = self.href.last().cloned();
        if let Some((block, _)) = &mut self.open {
            block.runs.push(Run::Text {
                text: text.to_owned(),
                style: None,
                props,
                href,
            });
        }
    }

    /// Markdown inside a paragraph carried as typed: inline HTML, a footnote's mark, a task's box.
    fn source_run(&mut self, text: &str) {
        self.ensure();
        let href = self.href.last().cloned();
        if let Some((block, _)) = &mut self.open {
            block.runs.push(source_run(text, href));
        }
    }

    /// Markdown carried as typed, one [`SOURCE`] paragraph a line; the first is a list item when
    /// the source opens one.
    fn opaque(&mut self, text: &str, unit: Range<usize>) {
        self.flush();
        for line in text.trim_end_matches(['\n', '\r']).split('\n') {
            self.at = unit.start;
            self.begin(BlockKind::Paragraph);
            if let Some((mut block, at)) = self.open.take() {
                block.style = Some(SOURCE.to_owned());
                let line = line.trim_suffix('\r');
                if !line.is_empty() {
                    block.runs.push(Run::plain(line));
                }
                self.push(block, at, unit.clone());
            }
        }
    }

    /// The picture just closed: a run when its bytes can be had, its source when they cannot.
    fn picture(&mut self) {
        let Some(image) = self.image.take() else {
            return;
        };
        let data = match image.url.strip_prefix("data:") {
            Some(uri) => data_uri(uri),
            None => (self.resolve)(&percent_decode(&image.url)),
        };
        let found = data.and_then(|data| Some((crate::picture::mime(&data)?, data)));
        let Some((mime, data)) = found else {
            let src = self.src;
            self.source_run(&src[image.range.clone()]);
            return;
        };
        if !image.url.starts_with("data:") {
            self.habits
                .spelling
                .pictures
                .entry(fnv(&data))
                .or_default()
                .push(image.url.clone());
        }
        self.ensure();
        let some = |s: String| (!s.is_empty()).then_some(s);
        if let Some((block, _)) = &mut self.open {
            block.runs.push(Run::Image {
                mime: mime.to_owned(),
                data,
                width: None,
                height: None,
                anchor: None,
                title: some(image.alt),
                description: some(image.title),
            });
        }
    }

    fn code_text(&mut self, text: &str) {
        for line in text.trim_suffix('\n').split('\n') {
            let id = self.doc.next_id();
            let mut block = Block::new(id, BlockKind::Paragraph);
            block.style = Some(PREFORMATTED.to_owned());
            if !line.is_empty() {
                block.runs.push(Run::plain(line));
            }
            let unit = self.unit.clone().unwrap_or(self.at..self.at);
            let line = self.line(unit.start);
            self.push(block, line, unit);
        }
    }

    /// The blocks, and the file they came from. A stretch of the file that made no block — a
    /// reference definition — is carried as source of its own.
    fn finish(self) -> (Vec<Block>, Source) {
        let Reader {
            src,
            doc,
            out,
            lines,
            units,
            mut hints,
            mut habits,
            ..
        } = self;
        let mut blocks: Vec<Block> = Vec::with_capacity(out.len());
        let mut spans: Vec<source::Span> = Vec::new();
        let mut carry =
            |range: Range<usize>, blocks: &mut Vec<Block>, spans: &mut Vec<source::Span>| {
                let gap = &src[range.clone()];
                // A quote's empty lines are its own separators, not something to carry.
                if gap.chars().all(|c| c.is_whitespace() || c == '>') {
                    return;
                }
                let start = line_start(src, range.start + (gap.len() - gap.trim_start().len()))
                    .max(range.start);
                let end = range.start + gap.trim_end().len();
                let mut made = Vec::new();
                for line in src[start..end].split('\n') {
                    let mut block = Block::new(doc.next_id(), BlockKind::Paragraph);
                    block.style = Some(SOURCE.to_owned());
                    let line = line.trim_suffix('\r');
                    if !line.is_empty() {
                        block.runs.push(Run::plain(line));
                    }
                    made.push(block);
                }
                blocks.extend(made.iter().cloned());
                spans.push(source::Span {
                    range: start..end,
                    lines: vec![Line::default(); made.len()],
                    blocks: made,
                    hints: Hints::default(),
                });
            };
        let mut at = 0;
        let mut i = 0;
        let mut out: Vec<Option<Block>> = out.into_iter().map(Some).collect();
        while i < out.len() {
            // A table, a fence or a stretch of source is one unit, and so are blocks sharing a
            // line, which cannot be written back apart.
            let range = units[i].clone();
            let mut end = range.end;
            let mut j = i;
            while j < out.len() && (units[j] == range || (..end).contains(&units[j].start)) {
                end = end.max(units[j].end);
                j += 1;
            }
            let start = range.start.max(at);
            carry(at..start, &mut blocks, &mut spans);
            let mut made: Vec<Block> = out[i..j].iter_mut().filter_map(Option::take).collect();
            blocks.extend(made.iter().cloned());
            for (block, line) in made.iter_mut().zip(&lines[i..j]) {
                if line.later.is_some() {
                    block.kind = BlockKind::Paragraph;
                }
            }
            spans.push(source::Span {
                range: start..end.max(start),
                lines: lines[i..j].to_vec(),
                blocks: made,
                hints: hints.remove(&range.start).unwrap_or_default(),
            });
            at = end.max(start);
            i = j;
        }
        carry(at..src.len(), &mut blocks, &mut spans);
        habits.spelling.italic = if habits.italic[1] > habits.italic[0] {
            '_'
        } else {
            '*'
        };
        habits.spelling.bold = if habits.bold[1] > habits.bold[0] {
            '_'
        } else {
            '*'
        };
        let most = (0..3).max_by_key(|n| (habits.bullets[*n], usize::from(*n == 0)));
        habits.spelling.bullet = ['-', '*', '+'][most.unwrap_or(0)];
        habits.spelling.wrap = wrapped_at(&mut habits.cut);
        (
            blocks,
            Source {
                text: src.to_owned(),
                bom: false,
                spans,
                spelling: habits.spelling,
                relinked: HashSet::new(),
            },
        )
    }
}

/// The width a file's paragraphs were wrapped at: nearly the longest line cut, so one
/// unbreakable address does not set it, and none unless half the cuts are where it ran out —
/// a file broken after each sentence has no width.
fn wrapped_at(cut: &mut [(usize, usize)]) -> Option<usize> {
    cut.sort_unstable();
    let (width, _) = *cut.get(cut.len().checked_sub(1 + cut.len() / 20)?)?;
    let full = cut
        .iter()
        .filter(|(line, next)| *line <= width && line + 1 + next > width)
        .count();
    (full * 2 >= cut.len()).then_some(width)
}

/// Where the line holding byte `at` starts.
fn line_start(src: &str, at: usize) -> usize {
    src[..at].rfind('\n').map_or(0, |n| n + 1)
}

/// How far into its line, past `quotes` levels of `>`, byte `at` is: where a list item's marker
/// or a paragraph's text starts.
fn column(src: &str, at: usize, quotes: u32) -> usize {
    let mut line = &src[line_start(src, at)..at];
    for _ in 0..quotes {
        let trimmed = line.trim_start_matches(' ');
        match trimmed.strip_prefix('>') {
            Some(rest) => line = rest.strip_prefix(' ').unwrap_or(rest),
            None => break,
        }
    }
    line.chars().count()
}

/// The first formatting in `style` that Markdown has no way to say — what a Markdown document
/// refuses rather than drops on save. Bold, italic, struck and code are said; `None` when that
/// is all there is.
#[must_use]
pub(crate) fn unsayable(style: &CharStyle) -> Option<&'static str> {
    let code = style
        .font_family
        .as_deref()
        .is_none_or(|f| f.eq_ignore_ascii_case(MONOSPACE));
    let set = |value: &Option<String>| value.as_deref().is_some_and(|v| v != "none");
    [
        (style.is_underlined(), tr!("underline")),
        (set(&style.color), tr!("a colour")),
        (set(&style.background), tr!("a highlight")),
        (style.font_size.is_some(), tr!("a size")),
        (!code, tr!("a font")),
        (
            style.letter_spacing.is_some() || style.letter_kerning.is_some(),
            tr!("letter spacing"),
        ),
        (
            style.text_position.is_some(),
            tr!("a raised or lowered position"),
        ),
        (
            set(&style.font_variant) && style.font_variant.as_deref() != Some("normal"),
            tr!("small capitals"),
        ),
        (set(&style.text_transform), tr!("a change of case")),
    ]
    .into_iter()
    .find_map(|(found, what)| found.then_some(what))
}

/// Whether an HTML tag is `<br>`, in any of its spellings.
fn is_line_break(tag: &str) -> bool {
    let name = tag
        .trim_start_matches('<')
        .trim_end_matches(['>', '/', ' ']);
    name.eq_ignore_ascii_case("br")
}

/// A run of Markdown carried as typed, in monospace so it reads as source.
fn source_run(text: &str, href: Option<String>) -> Run {
    Run::Text {
        text: text.to_owned(),
        style: Some(SOURCE.to_owned()),
        props: CharStyle {
            font_family: Some(MONOSPACE.to_owned()),
            ..CharStyle::default()
        },
        href,
    }
}

/// The bytes of a `data:` URI past its scheme — base64 or percent-encoded, as RFC 2397 allows.
fn data_uri(uri: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    let (head, body) = uri.split_once(',')?;
    if head.ends_with(";base64") {
        let cleaned: String = body.chars().filter(|c| !c.is_whitespace()).collect();
        base64::engine::general_purpose::STANDARD
            .decode(cleaned)
            .ok()
    } else {
        Some(percent_decode(body).into_bytes())
    }
}

/// `%20` back to a space: what a path in a link spells and a file name does not.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (bytes[i], bytes.get(i + 1), bytes.get(i + 2)) {
            (b'%', Some(&a), Some(&b)) if hex(a).is_some() && hex(b).is_some() => {
                out.push((hex(a).unwrap_or(0) * 16 + hex(b).unwrap_or(0)) as u8);
                i += 3;
            }
            (b, ..) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy_owned(out)
}

// ---------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------

/// Where an export's pictures go: files beside the Markdown, or `data:` URIs inside it — a choice
/// about where it will be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pictures {
    /// Each picture a file in this directory, relative to the Markdown — `![alt](dir/img-….png)`.
    /// The default.
    Files { dir: String },
    /// Each picture inside the markdown as a `data:` URI: one file, nothing beside it.
    Inline,
}

impl Pictures {
    /// The directory a Markdown file's pictures go in by default: `notes.md`'s are `notes.images`.
    #[must_use]
    pub fn beside(markdown_name: &str) -> Self {
        let file = markdown_name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(markdown_name);
        let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
        Self::Files {
            dir: format!("{stem}.images"),
        }
    }
}

/// A picture the export refers to and the caller writes: its bytes at `path`, relative to the
/// Markdown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub path: String,
    pub data: Vec<u8>,
}

/// An export: the Markdown and the pictures it names ([`Pictures::Files`]); empty for
/// [`Pictures::Inline`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Exported {
    pub markdown: String,
    pub pictures: Vec<Picture>,
}

impl Exported {
    /// Write the Markdown to `path` and each picture beside it. Returns the sentence to show.
    pub fn save(&self, path: &std::path::Path) -> Result<String, String> {
        let base = path.parent().unwrap_or(std::path::Path::new(""));
        if !base.as_os_str().is_empty() {
            std::fs::create_dir_all(base).map_err(|e| format!("{}: {e}", base.display()))?;
        }
        for picture in &self.pictures {
            let target = base.join(&picture.path);
            if let Some(dir) = target.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            grind_core::atomic::write(&target, &picture.data)
                .map_err(|e| format!("{}: {e}", target.display()))?;
        }
        grind_core::atomic::write(path, &self.markdown)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(self.summary(&path.display().to_string()))
    }

    /// "Wrote README.md, and 2 pictures in README.images." — what every shell says after one.
    #[must_use]
    pub fn summary(&self, name: &str) -> String {
        let dirs: BTreeSet<&str> = self
            .pictures
            .iter()
            .map(|p| p.path.rsplit_once('/').map_or(".", |(dir, _)| dir))
            .collect();
        match self.pictures.len() {
            0 => tr!("Wrote {name}.", name = name),
            n => tr_n!(
                "Wrote {name}, and {count} picture in {place}.",
                "Wrote {name}, and {count} pictures in {place}.",
                n,
                name = name,
                place = dirs.iter().copied().collect::<Vec<_>>().join(", ")
            ),
        }
    }
}

/// The pictures an export has met so far.
struct Out<'a> {
    mode: &'a Pictures,
    pictures: Vec<Picture>,
    /// The stretch of the file being written again, whose own paths come first.
    near: &'a str,
    /// The notes cited so far, and how many are labelled `[^1]` on: their texts follow the
    /// document's. A note past them is written as its mark.
    cited: usize,
    labelled: usize,
}

impl Out<'_> {
    /// Where the Markdown points for this picture. Named for its content, so one picture used
    /// twice is one file and an unchanged document re-exports to unchanged files. A picture read
    /// from a file points where it pointed.
    fn target(&mut self, mime: &str, data: &[u8], spelling: &Spelling) -> String {
        use base64::Engine as _;
        if let Some(url) = spelling.picture(fnv(data), self.near) {
            return url.to_owned();
        }
        match self.mode {
            Pictures::Inline => format!(
                "data:{mime};base64,{}",
                base64::engine::general_purpose::STANDARD.encode(data)
            ),
            Pictures::Files { dir } => {
                let name = format!("img-{:016x}.{}", fnv(data), extension(mime));
                let path = match dir.trim_end_matches(['/', '\\']) {
                    "" => name,
                    dir => format!("{dir}/{name}"),
                };
                if !self.pictures.iter().any(|p| p.path == path) {
                    self.pictures.push(Picture {
                        path: path.clone(),
                        data: data.to_vec(),
                    });
                }
                path
            }
        }
    }
}

/// FNV-1a, 64 bits: stable across machines and builds, which `DefaultHasher` does not promise.
pub(crate) fn fnv(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// A file extension for a picture's MIME type.
fn extension(mime: &str) -> &str {
    match mime.to_ascii_lowercase().as_str() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/svg+xml" => "svg",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        "image/tiff" => "tif",
        "image/heic" => "heic",
        _ => "bin",
    }
}

/// The blocks in `range` as CommonMark, pictures where `pictures` says. A numbered item is written
/// with the number it is shown with, and an item's later paragraph inside it. An index's entries
/// are left out. A footnote or endnote cited in them is `[^1]`, numbered in the order they are
/// cited, and its text follows the document's.
#[must_use]
pub fn export(doc: &Document, range: Range<usize>, pictures: &Pictures) -> Exported {
    let notes: Vec<&crate::marginal::Note> = doc
        .notes()
        .filter(|(at, _)| {
            range.contains(&at.block)
                && doc
                    .blocks
                    .get(at.block)
                    .is_some_and(|block| block.generated.is_none())
        })
        .map(|(_, note)| note)
        .collect();
    let places = crate::numbering::places(doc, range.end);
    let mut counted = Counted::default();
    let (blocks, lines): (Vec<Block>, Vec<Line>) = doc.blocks[range.clone()]
        .iter()
        .zip(&places[range])
        .filter(|(block, _)| block.generated.is_none())
        .map(|(block, place)| {
            let mut block = block.clone();
            let mut line = Line::default();
            if let BlockKind::ListItem { depth, .. } = block.kind {
                if place.label.as_deref() == Some("") && doc.list_marks.contains_key(&block.id) {
                    block.kind = BlockKind::Paragraph;
                    line.within = depth;
                }
                if block.kind != BlockKind::Paragraph {
                    line.marker = counted.marker(depth, place.number);
                }
            } else {
                counted = Counted::default();
            }
            (block, line)
        })
        .unzip();
    exported(&blocks, &lines, pictures, &notes)
}

/// The last item at each depth while a list is being exported: its number and its delimiter.
#[derive(Default)]
struct Counted(Vec<Option<(u32, char)>>);

impl Counted {
    /// The marker of an item numbered `number`; a bullet's is the writer's to choose. Markdown
    /// reads only a list's first number, so one that does not follow the item above starts a list
    /// of its own, which another delimiter does.
    fn marker(&mut self, depth: u32, number: Option<u32>) -> Option<String> {
        let depth = depth.max(1) as usize;
        self.0.resize(depth, None);
        let here = &mut self.0[depth - 1];
        *here = number.map(|number| {
            let delimiter = match *here {
                Some((last, delimiter)) if last.checked_add(1) == Some(number) => delimiter,
                Some((_, '.')) => ')',
                _ => '.',
            };
            (number, delimiter)
        });
        here.map(|(number, delimiter)| format!("{number}{delimiter}"))
    }
}

fn exported(
    blocks: &[Block],
    lines: &[Line],
    pictures: &Pictures,
    notes: &[&crate::marginal::Note],
) -> Exported {
    let mut sink = Out {
        mode: pictures,
        pictures: Vec::new(),
        near: "",
        cited: 0,
        labelled: notes.len(),
    };
    let mut markdown = fold(
        blocks,
        lines,
        &Hints::default(),
        &Spelling::default(),
        &mut sink,
    );
    if !markdown.is_empty() {
        markdown.push('\n');
    }
    for (at, note) in notes.iter().enumerate() {
        markdown.push('\n');
        markdown.push_str(&note_text(at + 1, note));
    }
    Exported {
        markdown,
        pictures: sink.pictures,
    }
}

/// A note's text as a footnote definition: `[^label]: ` before its first paragraph, the others
/// after a blank line and indented into it. Only its words are written; a page number or another
/// field is left out.
fn note_text(label: usize, note: &crate::marginal::Note) -> String {
    use crate::marginal::Part;
    let paragraphs: Vec<String> = note
        .paragraphs
        .iter()
        .map(|paragraph| {
            let text: String = paragraph
                .parts
                .iter()
                .filter_map(|part| match part {
                    Part::Text(text) => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            escape(text.replace(['\t', '\n'], " ").trim())
        })
        .filter(|text| !text.is_empty())
        .collect();
    let mut out = format!("[^{label}]:");
    for (at, paragraph) in paragraphs.iter().enumerate() {
        out.push_str(if at == 0 { " " } else { "\n\n    " });
        out.push_str(paragraph);
    }
    out.push('\n');
    out
}

/// What one block or group of blocks is written as, before the blank lines between them and any
/// quote's `>` are added.
struct Written {
    text: String,
    quote: u32,
    item: bool,
}

/// The list items open at each depth: the marker, and the column their text starts at — what a
/// nested item and an item's own later paragraphs are indented by.
#[derive(Default)]
struct Lists(Vec<(String, usize)>);

impl Lists {
    /// Where the text of an item at `depth` starts; 0 outside any list.
    fn indent(&self, depth: usize) -> usize {
        depth
            .checked_sub(1)
            .and_then(|d| self.0.get(d))
            .map_or(0, |(_, column)| *column)
    }

    /// The marker for an item at `depth` and the column it stands at: its own as read, or the
    /// one after its sibling's, or the file's bullet or `1.`, each only where it is `numbered` as
    /// the item is; at `column` when the file said where, if that is still inside the item around
    /// it.
    fn marker(
        &mut self,
        (depth, numbered): (usize, bool),
        own: Option<&str>,
        column: Option<usize>,
        bullet: char,
    ) -> (String, usize) {
        let depth = depth.max(1);
        self.0.truncate(depth);
        while self.0.len() < depth - 1 {
            let column = self.indent(self.0.len());
            self.0.push(("-".to_owned(), column + 2));
        }
        let marker = match (own, self.0.get(depth - 1)) {
            (Some(own), _) if is_number(own) == numbered => own.to_owned(),
            (_, Some((sibling, _))) if is_number(sibling) == numbered => next_marker(sibling),
            _ if numbered => "1.".to_owned(),
            _ => bullet.to_string(),
        };
        let column = column.unwrap_or(0).max(self.indent(depth - 1));
        self.0.truncate(depth - 1);
        self.0
            .push((marker.clone(), column + marker.chars().count() + 1));
        (marker, column)
    }
}

/// Whether a list marker is an ordered list's.
fn is_number(marker: &str) -> bool {
    marker.starts_with(|c: char| c.is_ascii_digit())
}

/// The marker after `marker` in its list: the next number, or the same bullet.
fn next_marker(marker: &str) -> String {
    let digits = marker.chars().take_while(char::is_ascii_digit).count();
    match marker[digits..].chars().next() {
        Some(delimiter @ ('.' | ')')) if digits > 0 => {
            let n: u64 = marker[..digits].parse().unwrap_or(0);
            format!("{}{delimiter}", n + 1)
        }
        _ => marker.to_owned(),
    }
}

/// Blocks as CommonMark, without a final newline. `lines` says where each block sat in the file
/// it was read from (empty for a document made here), `hints` how the file spelled its fences and
/// table rule, and `spelling` its habits.
fn fold(
    blocks: &[Block],
    lines: &[Line],
    hints: &Hints,
    spelling: &Spelling,
    pictures: &mut Out,
) -> String {
    let line = |k: usize| lines.get(k).cloned().unwrap_or_default();
    let mut written: Vec<Written> = Vec::new();
    let mut lists = Lists::default();
    let mut i = 0;
    while i < blocks.len() {
        let block = &blocks[i];
        let at = line(i);
        // Markdown has no empty paragraph: a blank line is only a separator.
        if is_blank(block) {
            i += 1;
            continue;
        }
        let item = matches!(block.kind, BlockKind::ListItem { .. }) && block.cell.is_none();
        let within = match at.within as usize {
            0 if !item && nested_after(blocks, i) => lists.0.len(),
            within => within,
        };
        if !item && within == 0 {
            lists = Lists::default();
        }
        let indent = " ".repeat(at.column.unwrap_or(0).max(lists.indent(within)));
        let width = spelling
            .wrap
            .map(|w| w.saturating_sub(2 * at.quote as usize));
        let text = if let Some(cell) = &block.cell {
            let end = blocks[i..]
                .iter()
                .position(|b| b.cell.as_ref().is_none_or(|c| c.table != cell.table))
                .map_or(blocks.len(), |n| i + n);
            let text = table(&blocks[i..end], hints, spelling, pictures);
            i = end;
            indented(&text, &indent)
        } else if is_source(block.style.as_deref()) && !item {
            let end = blocks[i..]
                .iter()
                .position(|b| {
                    !is_source(b.style.as_deref())
                        || b.cell.is_some()
                        || matches!(b.kind, BlockKind::ListItem { .. })
                })
                .map_or(blocks.len(), |n| i + n);
            let text = blocks[i..end]
                .iter()
                .map(Block::text)
                .collect::<Vec<_>>()
                .join("\n");
            i = end;
            indented(&text, &indent)
        } else if let Some(end) = code_block(blocks, i) {
            let text = fence(&blocks[i..end], hints);
            i = end;
            indented(&text, &indent)
        } else {
            i += 1;
            match block.kind {
                BlockKind::ListItem { depth, numbered } => {
                    let (marker, column) = lists.marker(
                        (depth as usize, numbered),
                        at.marker.as_deref(),
                        at.column,
                        spelling.bullet,
                    );
                    let first = format!("{}{marker} ", " ".repeat(column));
                    let rest = " ".repeat(first.chars().count());
                    let body = if is_source(block.style.as_deref()) {
                        block.text()
                    } else {
                        let lines = paragraph(block, spelling, pictures, width.is_some());
                        let lines: Vec<String> = lines
                            .iter()
                            .map(|l| wrap(&escape_start(l), rest.len(), width, &rest))
                            .collect();
                        lines.join(&format!("\\\n{rest}"))
                    };
                    if body.trim().is_empty() {
                        first.trim_end().to_owned()
                    } else {
                        format!("{first}{body}")
                    }
                }
                BlockKind::Heading { level } => {
                    // A heading is one line; a break inside it would end it.
                    let text = unprotect(&inline(&block.runs, spelling, pictures, false, false))
                        .replace('\n', " ");
                    format!(
                        "{indent}{} {}",
                        "#".repeat(level.clamp(1, 6) as usize),
                        text
                    )
                }
                BlockKind::Paragraph => {
                    let lines = paragraph(block, spelling, pictures, width.is_some());
                    let lead = indent.len();
                    let lines: Vec<String> = lines
                        .iter()
                        .map(|l| {
                            format!("{indent}{}", wrap(&escape_start(l), lead, width, &indent))
                        })
                        .collect();
                    lines.join("\\\n")
                }
            }
        };
        written.push(Written {
            text,
            quote: at.quote,
            item,
        });
    }
    join(&written)
}

/// Whether the code, table or carried source at `i` stands before a nested item, which would lose
/// its level if the list around it ended here.
fn nested_after(blocks: &[Block], mut i: usize) -> bool {
    while let Some(block) = blocks.get(i) {
        if let (BlockKind::ListItem { depth, .. }, None) = (&block.kind, &block.cell) {
            return *depth > 1;
        }
        if block.cell.is_some() || is_source(block.style.as_deref()) || is_blank(block) {
            i += 1;
        } else if let Some(end) = code_block(blocks, i) {
            i = end;
        } else {
            return false;
        }
    }
    false
}

/// A paragraph's lines between its hard breaks, as inline Markdown; spaces that must not become
/// a line's end are protected when it is going to be wrapped ([`unprotect`]).
fn paragraph(block: &Block, spelling: &Spelling, pictures: &mut Out, protect: bool) -> Vec<String> {
    let text = inline(&block.runs, spelling, pictures, protect, false);
    text.split('\n').map(str::to_owned).collect()
}

/// Every line of `text` after `indent`.
fn indented(text: &str, indent: &str) -> String {
    if indent.is_empty() {
        return text.to_owned();
    }
    text.split('\n')
        .map(|l| {
            if l.is_empty() {
                String::new()
            } else {
                format!("{indent}{l}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The pieces with what goes between them: a newline between two items of one list, a blank
/// line otherwise, and a quote's `>` before every line inside one.
fn join(written: &[Written]) -> String {
    let mut out = String::new();
    let prefix = |quote: u32| "> ".repeat(quote as usize);
    let column = |piece: &Written| piece.text.len() - piece.text.trim_start().len();
    let empty = |piece: &Written| !piece.text.trim_start().contains(' ');
    for (n, piece) in written.iter().enumerate() {
        if n > 0 {
            let before = &written[n - 1];
            out.push('\n');
            // A marker alone right under an item's text would be more of that text, or underline it.
            let hidden = empty(piece) && !empty(before) && column(piece) > column(before);
            if !(piece.item && before.item && piece.quote == before.quote) || hidden {
                out.push_str(prefix(piece.quote.min(before.quote)).trim_end());
                out.push('\n');
            }
        }
        let lines: Vec<String> = piece
            .text
            .split('\n')
            .map(|l| {
                let line = format!("{}{l}", prefix(piece.quote));
                if l.is_empty() {
                    line.trim_end().to_owned()
                } else {
                    line
                }
            })
            .collect();
        out.push_str(&unprotect(&lines.join("\n")));
    }
    out
}

/// A space that [`wrap`] may not break at — inside code or carried source.
const KEPT_SPACE: char = '\u{E000}';
/// A line's end inside carried source, which is not a hard break.
const KEPT_NEWLINE: char = '\u{E001}';

fn unprotect(text: &str) -> String {
    text.replace(KEPT_SPACE, " ").replace(KEPT_NEWLINE, "\n")
}

/// One line of a paragraph broken at spaces to stay within `width`, the first line starting
/// `lead` characters in and the rest after `indent`. Never before a word that would start a
/// block of its own at the front of a line (`#`, `-`, `>`, `1.`, …).
fn wrap(line: &str, lead: usize, width: Option<usize>, indent: &str) -> String {
    let Some(width) = width else {
        return line.to_owned();
    };
    let words: Vec<&str> = line.split(' ').collect();
    let mut out = String::new();
    let mut column = lead;
    for (n, word) in words.iter().enumerate() {
        let len = word.chars().count();
        if n > 0 {
            let fits = column + 1 + len <= width;
            if fits || word.is_empty() || column <= indent.len() || starts_block(word) {
                out.push(' ');
                column += 1;
            } else {
                out.push('\n');
                out.push_str(indent);
                column = indent.len();
            }
        }
        out.push_str(word);
        column += len;
    }
    out
}

/// Whether a line starting with `word` would be read as the start of a block, or would end the
/// paragraph before it.
fn starts_block(word: &str) -> bool {
    let digits = word.chars().take_while(char::is_ascii_digit).count();
    let only = |c: char| !word.is_empty() && word.chars().all(|w| w == c);
    // A bullet, a rule or a heading's hashes alone; a quote, a table row, a tag, a fence.
    only('-')
        || only('+')
        || only('*')
        || only('=')
        || only('#')
        || only('_')
        || word.starts_with(['>', '|', '<'])
        || word.starts_with("```")
        || word.starts_with("~~~")
        || (digits > 0 && matches!(word[digits..].chars().next(), Some('.' | ')')))
}

/// Where the code block starting at `i` ends, if one does: a run of code lines with the empty
/// paragraphs between them. Lines of monospace are a block only when there is more than one line,
/// so a paragraph that is one command stays `` `inline` ``; a preformatted style is a block alone.
fn code_block(blocks: &[Block], i: usize) -> Option<usize> {
    if !is_code_line(&blocks[i]) {
        return None;
    }
    let mut end = i + 1;
    for (j, block) in blocks.iter().enumerate().skip(end) {
        if is_code_line(block) {
            end = j + 1;
        } else if !is_blank(block) {
            break;
        }
    }
    let group = &blocks[i..end];
    let block = group.len() > 1
        || group.iter().any(|b| {
            is_preformatted(b.style.as_deref()) || b.runs.iter().any(|r| matches!(r, Run::Break))
        });
    block.then_some(end)
}

/// A preformatted paragraph, or one whose every visible character is monospace and unlinked.
fn is_code_line(block: &Block) -> bool {
    if block.cell.is_some() || is_source(block.style.as_deref()) {
        return false;
    }
    if is_preformatted(block.style.as_deref()) {
        return true;
    }
    block.kind == BlockKind::Paragraph
        && !is_blank(block)
        && block.runs.iter().all(|run| match run {
            Run::Text {
                text,
                style,
                props,
                href,
            } => {
                text.trim().is_empty()
                    || (href.is_none()
                        && !is_source(style.as_deref())
                        && props
                            .font_family
                            .as_deref()
                            .is_some_and(|f| f.eq_ignore_ascii_case(MONOSPACE)))
            }
            Run::Tab | Run::Break | Run::Bookmark { .. } => true,
            Run::Image { .. } | Run::Kept { .. } | Run::Note(_) => false,
        })
}

fn is_blank(block: &Block) -> bool {
    block.kind == BlockKind::Paragraph
        && block.cell.is_none()
        && !is_preformatted(block.style.as_deref())
        && !is_source(block.style.as_deref())
        && block.text().trim().is_empty()
}

fn fence(blocks: &[Block], hints: &Hints) -> String {
    let lines: Vec<String> = blocks.iter().map(super::model::Block::text).collect();
    // The fence must be longer than any run of backticks inside.
    let longest = lines.iter().map(|l| run_of(l, '`')).max().unwrap_or(0);
    let body = lines.join("\n");
    if let Some((open, close)) = &hints.fence {
        let mark = open.chars().next().unwrap_or('`');
        let width = open.chars().take_while(|c| *c == mark).count();
        let clear = lines.iter().all(|l| {
            let l = l.trim_start();
            !(l.starts_with(&mark.to_string().repeat(width.min(3)))
                && l.chars().take_while(|c| *c == mark).count() >= width)
        });
        if clear && !(mark == '`' && longest >= width) {
            let close = if close.is_empty() {
                mark.to_string().repeat(width)
            } else {
                close.clone()
            };
            return format!("{open}\n{body}\n{close}");
        }
    }
    let fence = "`".repeat((longest + 1).max(3));
    format!("{fence}\n{body}\n{fence}")
}

fn table(blocks: &[Block], hints: &Hints, spelling: &Spelling, pictures: &mut Out) -> String {
    let columns = blocks
        .iter()
        .filter_map(|b| b.cell.as_ref())
        .map(|c| c.column as usize + 1)
        .max()
        .unwrap_or(1);
    let mut rows: Vec<Vec<Vec<String>>> = Vec::new();
    let mut last: Option<&Cell> = None;
    for block in blocks {
        let Some(cell) = &block.cell else { continue };
        // Rows are in the order the cells are, and a cell may hold several blocks.
        if last.is_none_or(|l| l.row != cell.row) {
            rows.push(vec![Vec::new(); columns]);
        }
        // The header row is bold already; saying so again is noise.
        let head = rows.len() == 1;
        let text = unprotect(&inline(&block.runs, spelling, pictures, false, head));
        let row = rows.last_mut().expect("a row was just pushed");
        row[cell.column as usize].push(text.replace('\n', "<br>"));
        last = Some(cell);
    }
    let line = |cells: &[Vec<String>]| {
        let cells: Vec<String> = cells
            .iter()
            .map(|c| c.join("<br>").replace('|', "\\|"))
            .collect();
        format!("| {} |", cells.join(" | "))
    };
    let rule = hints
        .delimiter
        .as_ref()
        .filter(|d| d.trim_matches('|').split('|').count() == columns)
        .cloned()
        .unwrap_or_else(|| format!("|{}", " --- |".repeat(columns)));
    let mut lines = Vec::new();
    for (n, row) in rows.iter().enumerate() {
        lines.push(line(row));
        if n == 0 {
            lines.push(rule.clone());
        }
    }
    lines.join("\n")
}

fn run_of(text: &str, c: char) -> usize {
    let (mut best, mut now) = (0, 0);
    for ch in text.chars() {
        now = if ch == c { now + 1 } else { 0 };
        best = best.max(now);
    }
    best
}

/// The runs of a block as inline markdown, a hard break as a newline. Emphasis and links open
/// and close where they change rather than around every run, so `**a `b` c**` stays one span.
/// `protect` keeps spaces that must not end a line ([`KEPT_SPACE`]); `head` leaves bold unsaid,
/// as in a header row.
fn inline(
    runs: &[Run],
    spelling: &Spelling,
    pictures: &mut Out,
    protect: bool,
    head: bool,
) -> String {
    let runs = &*whole_source(runs);
    let mut writer = Inline {
        runs,
        spelling,
        head,
        out: String::new(),
        open: Vec::new(),
        trail: String::new(),
    };
    let mut n = 0;
    while n < runs.len() {
        match &runs[n] {
            Run::Text {
                text,
                style,
                props,
                href,
            } if !is_source(style.as_deref()) => {
                let body = text.trim();
                if body.is_empty() {
                    writer.trail.push_str(text);
                    n += 1;
                    continue;
                }
                // An address that is its own text is `<…>`, written whole.
                if let Some(href) = href
                    && let Some(end) = writer.autolink(n, href)
                {
                    writer.close(0);
                    let lead = &text[..text.len() - text.trim_start().len()];
                    writer.flush(lead);
                    let shown: String = runs[n..end].iter().map(Run::text).collect();
                    let _ = write!(writer.out, "<{}>", shown.trim());
                    shown[shown.trim_end().len()..].clone_into(&mut writer.trail);
                    n = end;
                    continue;
                }
                let lead = &text[..text.len() - text.trim_start().len()];
                let want = writer.wanted(props, href.as_deref());
                let keep = writer
                    .open
                    .iter()
                    .zip(&want)
                    .take_while(|(open, want)| open.kind == **want)
                    .count();
                writer.close(keep);
                writer.flush(lead);
                for kind in &want[keep..] {
                    writer.begin(kind, n);
                }
                let code = props
                    .font_family
                    .as_deref()
                    .is_some_and(|f| f.eq_ignore_ascii_case(MONOSPACE));
                let body = if code {
                    let ticks = "`".repeat(run_of(body, '`') + 1);
                    let pad = if body.starts_with('`') || body.ends_with('`') {
                        " "
                    } else {
                        ""
                    };
                    let body = if protect {
                        body.replace(' ', &KEPT_SPACE.to_string())
                    } else {
                        body.to_owned()
                    };
                    format!("{ticks}{pad}{body}{pad}{ticks}")
                } else {
                    escape(body)
                };
                writer.out.push_str(&body);
                text[text.trim_end().len()..].clone_into(&mut writer.trail);
            }
            Run::Tab => writer.trail.push('\t'),
            Run::Bookmark { .. } => {}
            Run::Break => {
                writer.close(0);
                writer.flush("");
                writer.out.push('\n');
            }
            other => {
                writer.close(0);
                writer.flush("");
                match other {
                    Run::Text { text, href, .. } => {
                        let text = text.replace('\n', &KEPT_NEWLINE.to_string());
                        let text = if protect {
                            text.replace(' ', &KEPT_SPACE.to_string())
                        } else {
                            text
                        };
                        match href {
                            Some(href) if !text.starts_with('[') => {
                                let _ = write!(writer.out, "[{text}]({})", destination(href));
                            }
                            _ => writer.out.push_str(&text),
                        }
                    }
                    Run::Image {
                        mime,
                        data,
                        title,
                        description,
                        ..
                    } => {
                        let alt = title.as_deref().or(description.as_deref()).unwrap_or("");
                        let alt = alt.replace('\n', " ");
                        let target = destination(&pictures.target(mime, data, spelling));
                        let _ = write!(writer.out, "![{}]({target}", escape(&alt));
                        // The long text is the link's title, so it comes back as the long text.
                        if let Some(description) =
                            description.as_deref().filter(|_| title.is_some())
                        {
                            let quoted = description
                                .replace('\\', "\\\\")
                                .replace('"', "\\\"")
                                .replace('\n', " ");
                            let _ = write!(writer.out, " \"{quoted}\"");
                        }
                        writer.out.push(')');
                    }
                    // A note is cited by its label; a field's value is what the reader sees.
                    Run::Note(note) => {
                        pictures.cited += 1;
                        if pictures.cited <= pictures.labelled {
                            let _ = write!(writer.out, "[^{}]", pictures.cited);
                        } else {
                            writer.out.push_str(&escape(&note.citation));
                        }
                    }
                    Run::Kept { text, .. } => writer.out.push_str(&escape(text)),
                    _ => {}
                }
            }
        }
        n += 1;
    }
    writer.close(0);
    writer.flush("");
    writer.out
}

/// The runs, with a tag, comment or picture that was carried over several lines in one run again:
/// ODF keeps the line's end inside it as a break, which Markdown would write as a hard one.
fn whole_source(runs: &[Run]) -> Cow<'_, [Run]> {
    let source = |run: &Run| match run {
        Run::Text {
            text, style, href, ..
        } if is_source(style.as_deref()) => Some((text.clone(), href.clone())),
        _ => None,
    };
    let broken = |at: usize, href: &Option<String>| match (runs.get(at), runs.get(at + 1)) {
        (Some(Run::Break), Some(next)) => source(next).filter(|(_, to)| to == href),
        _ => None,
    };
    let mut out = Vec::new();
    let mut n = 0;
    while let Some(run) = runs.get(n) {
        n += 1;
        let Some((first, href)) = source(run) else {
            out.push(run.clone());
            continue;
        };
        let mut lines = vec![first];
        while let Some((line, _)) = broken(n, &href) {
            lines.push(line);
            n += 2;
        }
        let soft = ends_inside(&lines);
        let mut lines = lines.into_iter();
        let mut text = lines.next().unwrap_or_default();
        for (line, soft) in lines.zip(soft) {
            if soft {
                text.push('\n');
                text.push_str(&line);
            } else {
                out.push(source_run(&text, href.clone()));
                out.push(Run::Break);
                text = line;
            }
        }
        out.push(source_run(&text, href));
    }
    Cow::Owned(out)
}

/// For each line of carried source but the last, whether it ends inside a tag or a picture.
fn ends_inside(lines: &[String]) -> Vec<bool> {
    if lines.len() < 2 {
        return Vec::new();
    }
    // A letter before each line: none of them starts a block, and none of their tags ends there.
    let text = format!("x{}", lines.join("\nx"));
    let mut undefined = |_: pulldown_cmark::BrokenLink<'_>| Some(("".into(), "".into()));
    let whole: Vec<Range<usize>> =
        Parser::new_with_broken_link_callback(&text, options(), Some(&mut undefined))
            .into_offset_iter()
            .filter(|(event, _)| {
                matches!(
                    event,
                    Event::InlineHtml(_) | Event::Start(Tag::Image { .. })
                )
            })
            .map(|(_, range)| range)
            .collect();
    text.match_indices('\n')
        .map(|(at, _)| whole.iter().any(|range| range.contains(&at)))
        .collect()
}

/// What is open around a run of text, outermost first: a link, then strong, emphasis, struck.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Mark {
    Link(String),
    Bold,
    Italic,
    Struck,
}

/// A mark as written: what it is, and what closes it.
struct Opened {
    kind: Mark,
    closer: String,
}

struct Inline<'a> {
    runs: &'a [Run],
    spelling: &'a Spelling,
    head: bool,
    out: String,
    open: Vec<Opened>,
    /// The spaces after the last text written, held back so a mark closes before them.
    trail: String,
}

impl Inline<'_> {
    fn wanted(&self, props: &CharStyle, href: Option<&str>) -> Vec<Mark> {
        let mut want = Vec::new();
        if let Some(href) = href {
            want.push(Mark::Link(href.to_owned()));
        }
        if props.is_bold() && !self.head {
            want.push(Mark::Bold);
        }
        if props.is_italic() {
            want.push(Mark::Italic);
        }
        if props.is_struck() {
            want.push(Mark::Struck);
        }
        want
    }

    /// Close every mark from `keep` up, innermost first.
    fn close(&mut self, keep: usize) {
        while self.open.len() > keep {
            let opened = self.open.pop().expect("longer than keep");
            self.out.push_str(&opened.closer);
        }
    }

    fn flush(&mut self, lead: &str) {
        self.out.push_str(&std::mem::take(&mut self.trail));
        self.out.push_str(lead);
    }

    /// Where a link to `href` from run `n` ends, when it is an address shown as itself.
    fn autolink(&self, n: usize, href: &str) -> Option<usize> {
        let end = self.link_end(n, href);
        let plain = self.runs[n..end].iter().all(
            |r| matches!(r, Run::Text { props, style, .. } if props.is_plain() && style.is_none()),
        );
        let shown: String = self.runs[n..end].iter().map(Run::text).collect();
        let shown = shown.trim();
        let address = shown == href && href.contains(':') && !href.contains([' ', '<', '>']);
        (plain && (address || href.strip_prefix("mailto:") == Some(shown))).then_some(end)
    }

    /// The run after the last of the link to `href` starting at `n`.
    fn link_end(&self, n: usize, href: &str) -> usize {
        self.runs[n..]
            .iter()
            .position(|r| !matches!(r, Run::Text { href: Some(h), .. } if h == href))
            .map_or(self.runs.len(), |k| n + k)
    }

    /// Open `kind` at run `n`, choosing how to close it from what lies either side.
    fn begin(&mut self, kind: &Mark, n: usize) {
        let (opener, closer) = match kind {
            Mark::Link(href) => {
                if self.out.ends_with('!') {
                    self.out.insert(self.out.len() - 1, '\\');
                }
                let end = self.link_end(n, href);
                let shown: String = self.runs[n..end].iter().map(Run::text).collect();
                let closer = match self.spelling.references.get(href) {
                    Some(id) if id.eq_ignore_ascii_case(shown.trim()) => "]".to_owned(),
                    Some(id) => format!("][{id}]"),
                    None => format!("]({})", destination(href)),
                };
                ("[".to_owned(), closer)
            }
            Mark::Struck => ("~~".to_owned(), "~~".to_owned()),
            Mark::Bold | Mark::Italic => {
                let wanted = |r: &Run| match r {
                    Run::Text { props, .. } if *kind == Mark::Bold => props.is_bold(),
                    Run::Text { props, .. } => props.is_italic(),
                    _ => false,
                };
                let end = self.runs[n..]
                    .iter()
                    .position(|r| !wanted(r))
                    .map_or(self.runs.len(), |k| n + k);
                let last = self.runs[end - 1].text();
                let after = if last.ends_with(char::is_whitespace) {
                    Some(' ')
                } else {
                    self.runs.get(end).and_then(|r| r.text().chars().next())
                };
                let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
                let preferred = if *kind == Mark::Bold {
                    self.spelling.bold
                } else {
                    self.spelling.italic
                };
                // `_` neither opens nor closes inside a word.
                let c = if word(self.out.chars().last()) || word(after) {
                    '*'
                } else {
                    preferred
                };
                let mark = c
                    .to_string()
                    .repeat(if *kind == Mark::Bold { 2 } else { 1 });
                (mark.clone(), mark)
            }
        };
        self.out.push_str(&opener);
        self.open.push(Opened {
            kind: kind.clone(),
            closer,
        });
    }
}

/// A picture's or a link's target as a link destination: in `<…>` when it holds what would end one.
fn destination(target: &str) -> String {
    if target.contains([' ', '(', ')', '<', '>']) {
        format!("<{}>", target.replace('<', "%3C").replace('>', "%3E"))
    } else {
        target.to_owned()
    }
}

/// Backslash-escape what would otherwise be read as markup inside a line, and nothing more, so an
/// edited line differs from what was typed only where it has to.
fn escape(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    for (i, &c) in chars.iter().enumerate() {
        let before = i.checked_sub(1).and_then(|j| chars.get(j)).copied();
        let after = chars.get(i + 1).copied();
        let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let needed = match c {
            '*' | '[' | ']' | '`' | '~' => true,
            '\\' => after.is_none_or(|a| a.is_ascii_punctuation()),
            // Inside a word `_` neither opens nor closes.
            '_' => !(word(before) && word(after)),
            // Only an entity or a tag starts here.
            '&' => after.is_some_and(|a| a.is_ascii_alphanumeric() || a == '#'),
            '<' => after.is_some_and(|a| a.is_ascii_alphabetic() || matches!(a, '/' | '!' | '?')),
            _ => false,
        };
        if needed {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A line without the spaces it starts with, which would indent it into a list or a code block,
/// and with what only matters at a line's start escaped: a heading, a bullet, a rule, a quote, a
/// numbered item.
fn escape_start(line: &str) -> String {
    let trimmed = line.trim_start_matches([' ', '\t']);
    let ends = |rest: &str| rest.is_empty() || rest.starts_with(char::is_whitespace);
    let only = |c: char| trimmed.trim_end().chars().all(|t| t == c || t == ' ');
    let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
    let numbered = digits > 0 && trimmed[digits..].strip_prefix(['.', ')']).is_some_and(ends);
    let needed = match trimmed.chars().next() {
        Some('>') => true,
        Some('#') => ends(trimmed.trim_start_matches('#')),
        Some(c @ ('-' | '+')) => ends(&trimmed[1..]) || only(c),
        Some('=') => only('='),
        _ => numbered,
    };
    if needed {
        let (number, rest) = trimmed.split_at(if numbered { digits } else { 0 });
        return format!("{number}\\{rest}");
    }
    trimmed.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Blocks outside a document, pictures as `data:` URIs.
    fn write(blocks: &[Block]) -> String {
        exported(blocks, &[], &Pictures::Inline, &[]).markdown
    }
    use std::assert_matches;

    fn kinds(doc: &Document) -> Vec<String> {
        doc.blocks
            .iter()
            .map(|b| format!("{:?}:{}", b.kind, b.text()))
            .collect()
    }

    #[test]
    fn the_wrap_width_is_read_only_from_lines_cut_where_it_ran_out() {
        let wrap = |text: &str| document(text, &nowhere).markdown.unwrap().spelling.wrap;
        assert_eq!(wrap("aaa bbb\nccc ddd\neee\n\nfff ggg\nhhh\n"), Some(7));
        assert_eq!(wrap("name\tvalue\\\nsecond line\n"), None);
        assert_eq!(
            wrap("One sentence.\nA second, much longer sentence.\nThree.\nAnd four.\n"),
            None
        );
        assert_eq!(wrap("No cuts at all.\n"), None);
        assert_eq!(
            wrap("aaa bbb\nccc d\neee fff\n\nggg h\niiii\n"),
            Some(7),
            "a shorter line is cut where the next word did not fit"
        );
    }

    #[test]
    fn headings_paragraphs_and_lists() {
        let doc = document(
            "# Title\n\nSome *words*.\n\n- a\n  - b\n- c\n\n1. one\n",
            &nowhere,
        );
        assert_eq!(
            kinds(&doc),
            [
                "Heading { level: 1 }:Title",
                "Paragraph:Some words.",
                "ListItem { depth: 1, numbered: false }:a",
                "ListItem { depth: 2, numbered: false }:b",
                "ListItem { depth: 1, numbered: false }:c",
                "ListItem { depth: 1, numbered: true }:one",
            ]
        );
    }

    #[test]
    fn inline_formatting_and_links() {
        let doc = document("**b** *i* ~~s~~ `c` [l](http://x.y)", &nowhere);
        let runs = &doc.blocks[0].runs;
        let find = |t: &str| {
            runs.iter()
                .find_map(|r| match r {
                    Run::Text {
                        text, props, href, ..
                    } if text == t => Some((props.clone(), href.clone())),
                    _ => None,
                })
                .unwrap()
        };
        assert!(find("b").0.is_bold());
        assert!(find("i").0.is_italic());
        assert!(find("s").0.is_struck());
        assert_eq!(find("c").0.font_family.as_deref(), Some(MONOSPACE));
        assert_eq!(find("l").1.as_deref(), Some("http://x.y"));
    }

    #[test]
    fn a_fence_is_preformatted_paragraphs_and_comes_back_a_fence() {
        let doc = document("```rust\nfn a() {}\n\nfn b() {}\n```\n", &nowhere);
        assert_eq!(doc.blocks.len(), 3);
        assert!(
            doc.blocks
                .iter()
                .all(|b| b.style.as_deref() == Some(PREFORMATTED))
        );
        assert_eq!(write(&doc.blocks), "```\nfn a() {}\n\nfn b() {}\n```\n");
    }

    #[test]
    fn a_table_is_cells_and_the_first_row_is_bold_unsaid() {
        let doc = document("| a | b |\n|---|---|\n| 1 | 2 |\n", &nowhere);
        assert_eq!(doc.blocks.len(), 4);
        let cell = doc.blocks[3].cell.as_ref().unwrap();
        assert_eq!((cell.row, cell.column), (1, 1));
        assert_matches!(&doc.blocks[0].runs[0], Run::Text { props, .. } if props.is_bold());
        assert_eq!(
            write(&doc.blocks),
            "| a | b |\n| --- | --- |\n| 1 | 2 |\n",
            "the header row is bold without saying so"
        );
    }

    #[test]
    fn what_is_written_reads_back_the_same() {
        let source = "# T\n\nA **bold** and *it* with `code` and [a link](http://a.b/c).\n\n- one\n  - two\n- three\n\nLine\\\nbreak\n";
        let doc = document(source, &nowhere);
        let written = write(&doc.blocks);
        assert_eq!(written, source);
        let again = document(&written, &nowhere);
        assert_eq!(kinds(&doc), kinds(&again));
    }

    #[test]
    fn markup_characters_in_text_are_escaped() {
        let mut doc = Document::empty();
        let id = doc.next_id();
        let mut block = Block::new(id, BlockKind::Paragraph);
        block.runs.push(Run::plain("# not a heading *or* [link]"));
        let written = write(&[block]);
        let back = document(&written, &nowhere);
        assert_eq!(back.blocks[0].text(), "# not a heading *or* [link]");
        assert_eq!(back.blocks[0].kind, BlockKind::Paragraph);
    }

    #[test]
    fn emphasis_keeps_its_spaces_outside_the_markers() {
        let mut props = CharStyle::default();
        props.set_bold(true);
        let runs = [Run::Text {
            text: " b ".to_owned(),
            style: None,
            props,
            href: None,
        }];
        assert_eq!(write(&[para(runs.to_vec())]), "**b** \n");
        let mut out = Out {
            mode: &Pictures::Inline,
            pictures: Vec::new(),
            near: "",
            cited: 0,
            labelled: 0,
        };
        let mut all = vec![Run::plain("a")];
        all.extend(runs);
        all.push(Run::plain("c"));
        assert_eq!(
            inline(&all, &Spelling::default(), &mut out, false, false),
            "a **b** c"
        );
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n-pixels-";

    fn picture(title: Option<&str>, description: Option<&str>) -> Block {
        let mut block = Block::new(crate::model::BlockId(1), BlockKind::Paragraph);
        block.runs = vec![
            Run::plain("See "),
            Run::Image {
                mime: "image/png".to_owned(),
                data: PNG.to_vec(),
                width: Some("4cm".to_owned()),
                height: None,
                anchor: None,
                title: title.map(str::to_owned),
                description: description.map(str::to_owned),
            },
        ];
        block
    }

    #[test]
    fn a_picture_is_a_file_named_for_its_bytes() {
        let blocks = [picture(Some("A chart"), None), picture(None, None)];
        let out = exported(&blocks, &[], &Pictures::beside("docs/README.md"), &[]);
        let path = format!("README.images/img-{:016x}.png", fnv(PNG));
        assert_eq!(
            out.markdown,
            format!("See ![A chart]({path})\n\nSee ![]({path})\n")
        );
        // The same picture twice is one file.
        assert_eq!(
            out.pictures,
            [Picture {
                path,
                data: PNG.to_vec()
            }]
        );
        // And the name is the same on every export.
        assert_eq!(
            exported(&blocks, &[], &Pictures::beside("README.md"), &[]),
            out
        );
    }

    #[test]
    fn a_picture_inline_is_a_data_uri_and_reads_back() {
        let written = write(&[picture(Some("A [chart]"), Some("Sales \"by\" month"))]);
        assert!(
            written.starts_with("See ![A \\[chart\\]](data:image/png;base64,"),
            "{written}"
        );
        let back = document(&written, &nowhere);
        let Run::Image {
            mime,
            data,
            title,
            description,
            ..
        } = &back.blocks[0].runs[1]
        else {
            panic!("{:?}", back.blocks[0].runs)
        };
        assert_eq!((mime.as_str(), data.as_slice()), ("image/png", PNG));
        assert_eq!(title.as_deref(), Some("A [chart]"));
        assert_eq!(description.as_deref(), Some("Sales \"by\" month"));
    }

    #[test]
    fn a_picture_is_found_through_the_resolver_or_is_its_source() {
        let resolve = |path: &str| (path == "my pics/a.png").then(|| PNG.to_vec());
        let doc = document("![one](my%20pics/a.png) ![two](missing.png)", &resolve);
        let runs = &doc.blocks[0].runs;
        assert_matches!(&runs[0], Run::Image { title, .. } if title.as_deref() == Some("one"));
        assert_eq!(doc.blocks[0].text(), "\u{fffc} ![two](missing.png)");
        // Bytes that are no picture stay the source too, and write back as it.
        let doc = document("![x](a.png)", &|_: &str| Some(b"text".to_vec()));
        assert_eq!(doc.blocks[0].text(), "![x](a.png)");
        assert_eq!(write(&doc.blocks), "![x](a.png)\n");
    }

    #[test]
    fn the_resolver_beside_a_file_reads_only_relative_paths() {
        let dir = std::env::temp_dir().join(format!("grind-md-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("img")).unwrap();
        std::fs::write(dir.join("img/a.png"), PNG).unwrap();
        let resolve = beside(&dir.join("notes.md"));
        assert_eq!(resolve("img/a.png").as_deref(), Some(PNG));
        let absolute = dir.join("img/a.png").display().to_string();
        assert_eq!(resolve(&absolute), None);
        assert_eq!(resolve("https://example.org/a.png"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_bang_before_a_link_is_not_a_picture() {
        let mut block = Block::new(crate::model::BlockId(1), BlockKind::Paragraph);
        block.runs = vec![
            Run::plain("Wow!"),
            Run::Text {
                text: "here".to_owned(),
                style: None,
                props: CharStyle::default(),
                href: Some("http://a.b".to_owned()),
            },
        ];
        let back = document(&write(&[block]), &nowhere);
        assert_eq!(back.blocks[0].text(), "Wow!here");
    }

    fn mono(text: &str) -> Run {
        Run::Text {
            text: text.to_owned(),
            style: None,
            props: CharStyle {
                font_family: Some(MONOSPACE.to_owned()),
                ..CharStyle::default()
            },
            href: None,
        }
    }

    fn para(runs: Vec<Run>) -> Block {
        let mut block = Block::new(crate::model::BlockId(1), BlockKind::Paragraph);
        block.runs = runs;
        block
    }

    /// One paragraph per line, every character monospace — how code is typed with `` ` ``.
    fn code(lines: &[&str]) -> Vec<Block> {
        lines
            .iter()
            .map(|l| para(if l.is_empty() { vec![] } else { vec![mono(l)] }))
            .collect()
    }

    #[test]
    fn monospace_paragraphs_are_one_fence_with_their_blank_lines_and_indentation() {
        let mut blocks = vec![para(vec![Run::plain("Example:")])];
        blocks.extend(code(&["sheet Costs {", "", "    col 1 width=\"4cm\"", "}"]));
        blocks.push(para(vec![Run::plain("After.")]));
        assert_eq!(
            write(&blocks),
            "Example:\n\n```\nsheet Costs {\n\n    col 1 width=\"4cm\"\n}\n```\n\nAfter.\n"
        );
    }

    #[test]
    fn markdown_inside_a_fence_is_left_as_written() {
        let blocks = code(&[
            "// its **value** is *this*",
            "# not a heading",
            "- not a list",
            "a_b [c](d) <e> & | \\",
        ]);
        let written = write(&blocks);
        assert_eq!(
            written,
            "```\n// its **value** is *this*\n# not a heading\n- not a list\na_b [c](d) <e> & | \\\n```\n"
        );
        let back = document(&written, &nowhere);
        let lines: Vec<String> = back.blocks.iter().map(Block::text).collect();
        assert_eq!(lines, blocks.iter().map(Block::text).collect::<Vec<_>>());
    }

    #[test]
    fn a_fence_inside_the_code_gets_a_longer_fence() {
        let blocks = code(&["```rust", "x", "```"]);
        assert_eq!(write(&blocks), "````\n```rust\nx\n```\n````\n");
        let back = document(&write(&blocks), &nowhere);
        assert_eq!(back.blocks.len(), 3);
        assert_eq!(back.blocks[0].text(), "```rust");
    }

    #[test]
    fn a_line_break_in_code_is_a_line_of_the_fence() {
        let blocks = [para(vec![
            mono("a()"),
            Run::Break,
            mono("  b()"),
            Run::Tab,
            mono("c"),
        ])];
        assert_eq!(write(&blocks), "```\na()\n  b()\tc\n```\n");
    }

    #[test]
    fn one_line_of_code_alone_stays_inline() {
        assert_eq!(write(&code(&["cargo test"])), "`cargo test`\n");
        // And code within prose is a span, not a block.
        let blocks = [
            para(vec![
                Run::plain("Run "),
                mono("cargo test"),
                Run::plain(" now"),
            ]),
            para(vec![Run::plain("then "), mono("cargo fmt")]),
        ];
        assert_eq!(write(&blocks), "Run `cargo test` now\n\nthen `cargo fmt`\n");
    }

    #[test]
    fn empty_paragraphs_around_code_stay_outside_the_fence() {
        let mut blocks = code(&["", "a", "b", "", ""]);
        blocks.push(para(vec![Run::plain("text")]));
        assert_eq!(write(&blocks), "```\na\nb\n```\n\ntext\n");
    }

    #[test]
    fn two_code_samples_apart_are_two_fences() {
        let mut blocks = code(&["a", "b"]);
        blocks.push(para(vec![Run::plain("between")]));
        blocks.extend(code(&["c", "d"]));
        assert_eq!(
            write(&blocks),
            "```\na\nb\n```\n\nbetween\n\n```\nc\nd\n```\n"
        );
    }

    #[test]
    fn code_meets_a_heading_and_a_list_cleanly() {
        let mut heading = Block::new(crate::model::BlockId(1), BlockKind::Heading { level: 2 });
        heading.runs = vec![Run::plain("Code")];
        let mut item = Block::new(crate::model::BlockId(1), BlockKind::bullet(1));
        item.runs = vec![Run::plain("item")];
        let mut blocks = vec![heading];
        blocks.extend(code(&["x", "y"]));
        blocks.push(item);
        let written = write(&blocks);
        assert_eq!(written, "## Code\n\n```\nx\ny\n```\n\n- item\n");
        let back = document(&written, &nowhere);
        assert_eq!(
            kinds(&back),
            [
                "Heading { level: 2 }:Code",
                "Paragraph:x",
                "Paragraph:y",
                "ListItem { depth: 1, numbered: false }:item"
            ]
        );
    }

    #[test]
    fn a_link_in_monospace_is_not_code() {
        let mut linked = mono("docs");
        if let Run::Text { href, .. } = &mut linked {
            *href = Some("http://a.b".to_owned());
        }
        let blocks = [para(vec![linked]), para(vec![mono("x")])];
        assert_eq!(write(&blocks), "[`docs`](http://a.b)\n\n`x`\n");
    }

    #[test]
    fn libre_office_s_preformatted_style_is_a_fence() {
        let mut blocks = code(&["a", "b"]);
        for block in &mut blocks {
            block.runs = vec![Run::plain(block.text())];
            block.style = Some("Preformatted_20_Text".to_owned());
        }
        let one = &mut blocks[..1];
        assert_eq!(write(one), "```\na\n```\n", "even a single line");
        assert_eq!(write(&blocks), "```\na\nb\n```\n");
    }

    #[test]
    fn preformatted_and_monospace_lines_together_are_one_fence() {
        let mut blocks = code(&["a", "", "b"]);
        blocks[1].style = Some(PREFORMATTED.to_owned());
        blocks[2].style = Some(PREFORMATTED.to_owned());
        assert_eq!(write(&blocks), "```\na\n\nb\n```\n");
    }

    #[test]
    fn a_fence_s_own_blank_lines_survive_the_round_trip() {
        let source = "```\n\n  a\n\n```\n";
        let doc = document(source, &nowhere);
        assert_eq!(doc.blocks.len(), 3);
        assert_eq!(write(&doc.blocks), source);
    }

    #[test]
    fn an_export_writes_its_pictures_beside_it_and_says_so() {
        let dir = std::env::temp_dir().join(format!("grind-md-save-{}", std::process::id()));
        let path = dir.join("new/notes.md");
        let mut other = picture(None, None);
        if let Run::Image { data, .. } = &mut other.runs[1] {
            data.push(1);
        }
        let say = |blocks: &[Block]| {
            let out = exported(blocks, &[], &Pictures::beside("notes.md"), &[]);
            let said = out.save(&path).unwrap();
            assert_eq!(std::fs::read_to_string(&path).unwrap(), out.markdown);
            for picture in &out.pictures {
                let written = std::fs::read(dir.join("new").join(&picture.path)).unwrap();
                assert_eq!(written, picture.data);
            }
            said.replace(&path.display().to_string(), "notes.md")
        };
        let one = picture(None, None);
        assert_eq!(say(&[para(vec![Run::plain("a")])]), "Wrote notes.md.");
        assert_eq!(
            say(std::slice::from_ref(&one)),
            "Wrote notes.md, and 1 picture in notes.images."
        );
        assert_eq!(
            say(&[one, other]),
            "Wrote notes.md, and 2 pictures in notes.images."
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_picture_file_is_named_for_its_type() {
        for (mime, name) in [
            ("image/png", "png"),
            ("IMAGE/JPEG", "jpg"),
            ("image/jpg", "jpg"),
            ("image/gif", "gif"),
            ("image/svg+xml", "svg"),
            ("image/webp", "webp"),
            ("image/bmp", "bmp"),
            ("image/tiff", "tif"),
            ("image/heic", "heic"),
            ("image/x-emf", "bin"),
        ] {
            assert_eq!(extension(mime), name, "{mime}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_resolver_reads_no_address_and_no_rooted_path() {
        assert_eq!(nowhere("a.png"), None);
        let dir = std::env::temp_dir().join(format!("grind-md-odd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let resolve = beside(&dir.join("notes.md"));
        for name in ["c:a.png", "\\a.png"] {
            std::fs::write(dir.join(name), PNG).unwrap();
            assert_eq!(resolve(name), None, "{name}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_marker_follows_its_sibling_or_the_files_bullet() {
        let mut lists = Lists::default();
        let mut next = |depth, numbered| lists.marker((depth, numbered), None, None, '*');
        assert_eq!(
            next(3, false),
            ("*".to_owned(), 4),
            "two levels never written"
        );
        assert_eq!(next(1, true), ("1.".to_owned(), 0));
        assert_eq!(next(2, false), ("*".to_owned(), 3));
        assert_eq!(next(2, false), ("*".to_owned(), 3), "beside it, not inside");
        assert_eq!(next(1, true), ("2.".to_owned(), 0));
        for (marker, after) in [
            ("9.", "10."),
            ("9)", "10)"),
            ("-", "-"),
            (".", "."),
            (")", ")"),
        ] {
            assert_eq!(next_marker(marker), after);
        }
    }

    fn item(text: &str, numbered: bool) -> Block {
        let mut block = para(vec![Run::plain(text)]);
        block.kind = BlockKind::ListItem { depth: 1, numbered };
        block
    }

    #[test]
    fn a_paragraph_between_ends_a_list() {
        let blocks = [
            item("a", true),
            item("b", true),
            para(vec![Run::plain("t")]),
            item("c", true),
        ];
        assert_eq!(write(&blocks), "1. a\n2. b\n\nt\n\n1. c\n");
    }

    #[test]
    fn carried_source_ends_where_the_next_thing_starts() {
        let source = |text: &str| {
            let mut block = para(vec![Run::plain(text)]);
            block.style = Some(SOURCE.to_owned());
            block
        };
        let prose = || para(vec![Run::plain("a*b")]);
        assert_eq!(
            write(&[prose(), source("<b>"), source("</b>"), prose()]),
            "a\\*b\n\n<b>\n</b>\n\na\\*b\n"
        );
        let mut cell = source("<i>");
        cell.cell = Some(Cell::new("T".to_owned(), 0, 0));
        assert_eq!(write(&[source("<b>"), cell]), "<b>\n\n| \\<i> |\n| --- |\n");
        let mut listed = source("<i>");
        listed.kind = BlockKind::bullet(1);
        assert_eq!(write(&[source("<b>"), listed]), "<b>\n\n- <i>\n");
    }

    #[test]
    fn a_line_is_cut_where_the_width_runs_out() {
        assert_eq!(wrap("aaa bbb", 0, Some(7), ""), "aaa bbb");
        assert_eq!(wrap("aaa bbb", 0, Some(6), ""), "aaa\nbbb");
        assert_eq!(wrap("aaa bbb", 2, Some(8), "  "), "aaa\n  bbb");
        assert_eq!(wrap("aaa - bbb", 0, Some(3), ""), "aaa -\nbbb");
    }

    #[test]
    fn what_starts_a_block_at_the_front_of_a_line() {
        for word in [
            "-", "+", "*", "===", "##", "__", ">x", "|", "<b>", "```", "~~~", "12.", "1)",
        ] {
            assert!(starts_block(word), "{word}");
        }
        for word in ["", "a", "-a", "12", "12a", ".", ")"] {
            assert!(!starts_block(word), "{word}");
        }
    }

    #[test]
    fn the_width_of_a_file_is_where_most_of_its_lines_ran_out() {
        assert_eq!(wrapped_at(&mut [(7, 3), (7, 3), (10, 3)]), Some(10));
        assert_eq!(wrapped_at(&mut [(8, 1), (8, 1), (10, 3)]), None);
        assert_eq!(wrapped_at(&mut []), None);
        let quoted = "> aaa bbb\n> ccc ddd\n> eee\n";
        let doc = document(&format!("{quoted}\n{quoted}"), &nowhere);
        assert_eq!(doc.markdown.unwrap().spelling.wrap, Some(9));
    }

    #[test]
    fn code_ends_at_a_table() {
        let mut blocks = code(&["a", "b"]);
        let mut cell = para(vec![mono("c")]);
        cell.cell = Some(Cell::new("T".to_owned(), 0, 0));
        blocks.push(cell);
        assert_eq!(write(&blocks), "```\na\nb\n```\n\n| `c` |\n| --- |\n");
    }

    #[test]
    fn a_fence_is_spelled_as_the_file_had_it_while_it_can_hold_the_code() {
        let spelled = |open: &str, close: &str, lines: &[&str]| {
            let hints = Hints {
                fence: Some((open.to_owned(), close.to_owned())),
                ..Hints::default()
            };
            fence(&code(lines), &hints)
        };
        assert_eq!(spelled("```rust", "```", &["x"]), "```rust\nx\n```");
        assert_eq!(spelled("~~~~", "", &["~~~"]), "~~~~\n~~~\n~~~~");
        assert_eq!(spelled("~~~~", "~~~~", &["~~~~~"]), "```\n~~~~~\n```");
        assert_eq!(spelled("```", "```", &["a ``` b"]), "````\na ``` b\n````");
        assert_eq!(spelled("~~~", "~~~", &["a ``` b"]), "~~~\na ``` b\n~~~");
    }

    fn inline_with(runs: &[Run], spelling: &Spelling) -> String {
        let mut out = Out {
            mode: &Pictures::Inline,
            pictures: Vec::new(),
            near: "",
            cited: 0,
            labelled: 0,
        };
        inline(runs, spelling, &mut out, false, false)
    }

    #[test]
    fn code_with_a_backtick_at_either_end_is_padded() {
        let written = |text: &str| inline_with(&[mono(text)], &Spelling::default());
        assert_eq!(written("`a"), "`` `a ``");
        assert_eq!(written("a`"), "`` a` ``");
        assert_eq!(written("a`b"), "``a`b``");
    }

    #[test]
    fn what_a_link_shows_is_written_as_it_was_carried() {
        let to = |text: &str| {
            let run = source_run(text, Some("http://a.b".to_owned()));
            inline_with(&[run], &Spelling::default())
        };
        assert_eq!(to("<kbd>"), "[<kbd>](http://a.b)");
        assert_eq!(to("[x][y]"), "[x][y]");
        let field = Run::Kept {
            xml: "<text:date/>".to_owned(),
            text: "3 * 4".to_owned(),
        };
        assert_eq!(inline_with(&[field], &Spelling::default()), "3 \\* 4");
    }

    #[test]
    fn an_underscore_is_emphasis_only_between_words() {
        let spelling = Spelling {
            italic: '_',
            ..Spelling::default()
        };
        let mut props = CharStyle::default();
        props.set_italic(true);
        let y = Run::Text {
            text: "y".to_owned(),
            style: None,
            props,
            href: None,
        };
        let written = |runs: &[Run]| inline_with(runs, &spelling);
        assert_eq!(written(std::slice::from_ref(&y)), "_y_");
        assert_eq!(written(&[Run::plain("x"), y.clone()]), "x*y*");
        assert_eq!(written(&[y, Run::plain("z")]), "*y*z");
    }

    #[test]
    fn a_character_is_escaped_only_where_it_would_be_markup() {
        for (text, written) in [
            ("a\\", "a\\\\"),
            ("\\*", "\\\\\\*"),
            ("\\a", "\\a"),
            ("a_b", "a_b"),
            ("_a", "\\_a"),
            ("a_", "a\\_"),
            ("&amp", "\\&amp"),
            ("&#3", "\\&#3"),
            ("a & b", "a & b"),
            ("<a", "\\<a"),
            ("</", "\\</"),
            ("<!", "\\<!"),
            ("<?", "\\<?"),
            ("1 < 2", "1 < 2"),
        ] {
            assert_eq!(escape(text), written, "{text}");
        }
        for (line, written) in [
            ("  12. x", "12\\. x"),
            ("1) x", "1\\) x"),
            ("  # x", "\\# x"),
            ("#x", "#x"),
            ("-5", "-5"),
            ("--anonymous", "--anonymous"),
            ("- x", "\\- x"),
            ("+", "\\+"),
            ("---", "\\---"),
            ("===", "\\==="),
            ("= x", "= x"),
            ("> x", "\\> x"),
            (". x", ". x"),
            ("12 x", "12 x"),
        ] {
            assert_eq!(escape_start(line), written, "{line}");
        }
    }

    fn texts(markdown: &str) -> Vec<String> {
        let doc = document(markdown, &nowhere);
        doc.blocks.iter().map(Block::text).collect()
    }

    #[test]
    fn what_has_no_block_of_its_own_is_carried_line_by_line() {
        assert_eq!(
            texts("A[^1].\n\n[^1]: *Note* text.\n\n    More.\n"),
            ["A[^1].", "[^1]: *Note* text.", "", "    More."]
        );
        assert_eq!(
            texts("---\ntitle: x\n---\n\n# Hi\n"),
            ["---", "title: x", "---", "Hi"]
        );
        assert_eq!(
            texts("a\n\n\n[x]: http://b\n\n[y]: http://c\n"),
            ["a", "[x]: http://b", "", "[y]: http://c"]
        );
        assert_eq!(
            texts("> a\n>\n> ---\n>\n> <b>\n> c\n> </b>\n"),
            ["a", "---", "<b>", "c", "</b>"]
        );
    }

    #[test]
    fn a_table_is_named_past_the_ones_before_it() {
        let table = "| a |\n|---|\n";
        let doc = document(&format!("{table}\ntext\n\n{table}"), &nowhere);
        let names: Vec<_> = doc
            .blocks
            .iter()
            .filter_map(|b| b.cell.as_ref())
            .map(|c| c.table.as_str())
            .collect();
        assert_eq!(names, ["Table1", "Table2"]);
    }

    #[test]
    fn an_item_that_states_its_number_starts_its_list_there() {
        let doc = document("3. c\n4. d\n", &nowhere);
        let mark = &doc.list_marks[&doc.blocks[0].id];
        assert_eq!((mark.start, mark.first), (Some(3), true));
        assert_eq!(doc.list_marks.len(), 1);
    }

    #[test]
    fn a_line_broken_in_a_pictures_text_is_a_space() {
        let doc = document("![a\nb](x.png)", &|_: &str| Some(PNG.to_vec()));
        assert_matches!(&doc.blocks[0].runs[0], Run::Image { title, .. } if title.as_deref() == Some("a b"));
    }

    #[test]
    fn a_files_emphasis_is_the_one_it_uses_most() {
        let spelled = |text: &str| {
            let spelling = document(text, &nowhere).markdown.unwrap().spelling;
            (spelling.italic, spelling.bold)
        };
        assert_eq!(spelled("_a_ _b_ *c*\n"), ('_', '*'));
        assert_eq!(spelled("__a__ __b__ **c**\n"), ('*', '_'));
        assert_eq!(spelled("_a_ *b* __c__ **d**\n"), ('*', '*'));
    }

    #[test]
    fn what_markdown_cannot_say_is_named() {
        let style = |set: fn(&mut CharStyle)| {
            let mut style = CharStyle::default();
            set(&mut style);
            unsayable(&style)
        };
        assert_eq!(style(|_| {}), None);
        assert_eq!(style(|s| s.color = Some("none".into())), None);
        assert_eq!(
            style(|s| s.color = Some("#ff0000".into())),
            Some("a colour")
        );
        assert_eq!(
            style(|s| s.letter_spacing = Some("1pt".into())),
            Some("letter spacing")
        );
        assert_eq!(
            style(|s| s.letter_kerning = Some("true".into())),
            Some("letter spacing")
        );
        assert_eq!(style(|s| s.font_variant = Some("normal".into())), None);
        assert_eq!(
            style(|s| s.font_variant = Some("small-caps".into())),
            Some("small capitals")
        );
    }

    #[test]
    fn a_percent_escape_needs_two_digits() {
        assert_eq!(percent_decode("a%20b%2Fc"), "a b/c");
        for text in ["%zz", "%2z", "%z2", "100%", "%2"] {
            assert_eq!(percent_decode(text), text);
        }
    }

    #[test]
    fn names_and_empty_input() {
        for name in ["a.md", "A.MD", "x/y.markdown"] {
            assert!(is_markdown_name(name), "{name}");
        }
        for name in ["a.fodt", ".md", "md", "a.md.fodt"] {
            assert!(!is_markdown_name(name), "{name}");
        }
        assert_eq!(document("", &nowhere).blocks.len(), 1);
        assert!(crate::open_bytes("a.txt", b"x").is_err());
        let doc = crate::open_bytes("dir/notes.md", b"# Hi\n").unwrap();
        assert!(doc.markdown.is_some());
    }
}
