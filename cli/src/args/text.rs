// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later
//! `grind text`'s verbs, and what each takes: one struct a verb, which `run_text` hands to the
//! verb's function.

use std::path::PathBuf;

use clap::{Args, Subcommand};

use super::{Lines, Side, text_starter};
use crate::{paper, style};

/// `grind text`: deliberately narrower than `grind sheet` (`doc/text-core.md`).
#[derive(Subcommand)]
pub(crate) enum TextCommand {
    /// Convert a Word document into an ODF text document
    ///
    /// Reads `.docx`; grind does not write Word documents. Nothing is fetched and no macro runs.
    /// The result is an ordinary ODF document, which every other command then works on.
    Import(Import),

    /// Create an empty document
    ///
    /// The file format comes from the extension: .odt writes a zip, .grind the projection, and
    /// anything else — including a name with no extension — one flat XML file that git diff can
    /// read.
    New(New),

    /// Print the document as plain text, one block per line
    View(View),

    /// Move a caret by lines, or to the ends of its line, and print where it lands
    ///
    /// Down-arrow, Up-arrow, Home and End, from a script. Lines depend on a width, counted here in
    /// characters: `--width 40` means forty.
    Caret(Caret),

    /// Print one block
    Get(Get),

    /// Replace a block's text, keeping its kind and its style
    ///
    /// Bookmarks on the block are kept.
    Set(Set),

    /// Insert text at a caret, without disturbing the rest of the block
    ///
    /// What typing does, where `set` replaces a whole block. The text takes the formatting of the
    /// text at the caret.
    ///
    /// With --markdown, the notation is read as it is typed: `**bold**` becomes bold and its
    /// markers go, as do `*italic*`, `__underline__`, `~~struck~~` and `` `code` ``; `# ` at the
    /// front of a block makes it a heading, `- ` a list item and `1. ` a numbered one, and ```
    /// fences a code paragraph. One undo step for the whole text.
    Type(Type),

    /// Insert a table, or print the one at an address
    ///
    /// A cell of a table holds blocks — paragraphs, headings, lists — so every other command works
    /// inside a table unchanged: `p12` is the twelfth block whether it is in a table or not. A new
    /// table has an empty paragraph in every cell, inserted in one undo step.
    ///
    /// With --cells the table arrives filled, the way a table pasted from another program does:
    /// tab-separated rows, one per line, or HTML holding a table, as a spreadsheet or a web page
    /// puts it on the clipboard.
    ///
    /// table-width sets its column widths, table-merge merges cells and table-header repeats its
    /// first rows on every page. Borders cannot be set; ones a document already has are kept.
    Table(Table),

    /// Make a table's first rows its header rows, which repeat on every page it goes on over
    ///
    /// `text table-header report.odt p12` marks the first row of the table `p12` is in, and 0 rows
    /// marks none.
    TableHeader(TableHeader),

    /// Set how wide a table's column is, or make its columns equally wide
    ///
    /// `text table-width report.odt p12 1 3cm` makes the first column of the table `p12` is in 3 cm
    /// wide. The table keeps its width: the next column gives or takes the difference, and the one
    /// before the last does for the last. `--equal` makes every column as wide as the others, and
    /// with neither the widths are listed.
    TableWidth(TableWidth),

    /// Merge cells of a table into one — or with `--unmerge`, take a merge away
    ///
    /// `text table-merge report.odt p12:p15` makes one cell of the rectangle between the cells
    /// p12 and p15 are in, and of any merged cell it would cut. What the cells hold follows each
    /// other in reading order, empty ones left out. `--unmerge` with a block of a merged cell makes
    /// it several again, with everything it holds in the first.
    TableMerge(TableMerge),

    /// Insert empty rows or columns into a table
    ///
    /// `text table-insert report.odt p12 below` puts a row below the one the cell p12 is in, and
    /// a range such as p12:p15 as many as its cells cover. The new ones look like the row or column
    /// beside them, a merged cell they go through grows, and the table keeps its width. Refused in
    /// a document with a table that calculates.
    TableInsert(TableInsert),

    /// Delete rows or columns of a table, and all they hold
    ///
    /// `text table-delete report.odt p12 rows` takes out the row the cell p12 is in. A merged cell
    /// that goes on past it shrinks and keeps what it says; the table goes with its last row or
    /// column. Refused in a document with a table that calculates.
    TableDelete(TableDelete),

    /// Import Markdown (CommonMark) into the document
    ///
    /// Headings, paragraphs, nested lists, bold, italic, strikethrough, `code`, links, fenced
    /// code, pipe tables and pictures become what they are in the document. A picture is embedded
    /// from a `data:` URI or a relative path beside the Markdown file — never an absolute path or
    /// a URL — and becomes its alt text when it cannot be found. Rules and raw HTML are dropped,
    /// and an ordered list becomes a bulleted one. One undo step. `-` reads standard input, whose
    /// pictures can only be `data:` URIs.
    ImportMd(ImportMd),

    /// Export the document, or a range of it, as Markdown (CommonMark)
    ///
    /// Underline, colour, size, bookmarks and picture sizes have no Markdown spelling and are left
    /// out. A table's first row becomes its header. Prints to stdout unless --out names a file.
    ///
    /// Each picture is written as a file beside the Markdown — for `notes.md`, in `notes.images/`,
    /// or in --images-dir — named for its content, so an unchanged document exports to unchanged
    /// files. --inline-images puts them in the Markdown as `data:` URIs instead, which is what
    /// stdout gets unless --images-dir is given.
    ///
    /// A Word document (.docx) is read as `grind text import` reads it, with no file in between;
    /// what did not come across is said on standard error.
    ExportMd(ExportMd),

    /// Give a picture its alternative text — what a screen reader says and markdown's `![alt]`
    ///
    /// The address is the picture's own position, e.g. p4+0 for a picture at the front of p4.
    /// `--description` is the longer text (`svg:desc`); both are replaced, so a picture given
    /// no `--description` has none, and an empty title removes the short one.
    Alt(Alt),

    /// Give a picture a new size
    ///
    /// The address is the picture's own position, e.g. p4+0. Both lengths are given, e.g.
    /// `--width 8cm --height 6cm`; nothing else about the picture changes.
    ResizeImage(ResizeImage),

    /// Move a picture to another place in the text
    ///
    /// The picture at FROM goes to the caret TO, both addresses such as p4+0 and p9+12. A
    /// paragraph that held only the picture goes with it.
    MoveImage(MoveImage),

    /// Export the document as a PDF, ready to print
    ///
    /// A PDF/A-2b file, the archival form every viewer opens. Laid out on the page the document
    /// states — or on `--paper` — in the fonts it names, or their metric-compatible twins, or the
    /// bundled Liberation faces; the report says which. A character none of them has prints as
    /// an empty box.
    /// Paper is ISO 216 only: `a4`, `a5`, `a3-landscape`, …. The same document always writes
    /// the same bytes.
    ///
    /// A Word document (.docx) is read as `grind text import` reads it, with no file in between;
    /// what did not come across is said on standard error.
    ExportPdf(ExportPdf),

    /// List the pages the document prints on: where each begins and ends
    ///
    /// One line per page — its number, the first character on it and one past the last, as
    /// addresses `grind text get` takes. Typeset exactly as `export-pdf` typesets, so these are
    /// the PDF's own page breaks.
    Pages(Pages),

    /// Print where on its page a caret is
    ///
    /// The page, from 1, then the caret's x, the top of its line and the line's height, in
    /// points from the page's top-left corner. Typeset exactly as `export-pdf` typesets.
    Locate(Locate),

    /// Print the caret a point on a page means — what a click there would select
    ///
    /// The nearest line's nearest character, so a point in a margin or under the last line
    /// still answers. Printed as an address `grind text get` takes.
    Hit(Hit),

    /// Draw one page as a PNG — the print preview, exactly as the PDF prints it
    Preview(Preview),

    /// Insert an image at a caret, from a file on disk, or replace the one there
    ///
    /// The image counts as one character position. What kind of picture it is, is read from
    /// the file's content, and a file that is no picture is refused unless --mime names its type; --width and --height are lengths such as `5cm`, and both
    /// are optional. With --replace, the picture at that position gets the new one in its place:
    /// as wide as it was, as tall as the new picture's shape makes it, its alternative text kept.
    Image(Image),

    /// Erase a range of characters, leaving the blocks that hold them
    ///
    /// `delete` removes blocks; this removes text. A range that crosses a block boundary
    /// closes the boundary up, leaving one block that keeps the first one's kind and style —
    /// one undo step, however many blocks it spanned.
    Erase(Erase),

    /// Split a block in two at a caret
    ///
    /// The Return key. The second half keeps the first's kind and style, except that a heading
    /// split at its very end leaves a body paragraph behind it. On an empty list item it ends the
    /// list instead, as a second Return after the last item does.
    Split(Split),

    /// Start a page: split a paragraph there, or begin one at a paragraph
    ///
    /// The Ctrl+Enter key. At a position inside a paragraph (p3+12) the paragraph is split and
    /// the second part starts a page; at a whole paragraph (p3) that paragraph starts one. Written
    /// as LibreOffice writes it, so the break is the same one there.
    Break(Break),

    /// Set the page the document is set on: paper, orientation and margins
    ///
    /// With nothing to set, prints the page as it is. The paper's size replaces the page's and
    /// keeps its margins; lengths take a unit, e.g. 2cm or 15mm. Written where LibreOffice keeps
    /// the page, changing nothing else there.
    PageSetup(PageSetup),

    /// Join a block with the one after it
    ///
    /// The Backspace key, seen from the block above it. The first block's kind and style are
    /// the ones that survive.
    Join(Join),

    /// Print the document as its projection — the plain-text form
    ///
    /// The same text a `.grind` file holds, and what each window's source view shows. Every
    /// command here also reads a `.grind` file directly.
    Project(Project),

    /// Insert a block before an address, or at the end
    Insert(Insert),

    /// Delete a block or a range of them
    Delete(Delete),

    /// Move a range of blocks so that it starts at an address
    ///
    /// With outline addresses this moves whole sections: `grind text move report.fodt §3.2 §1`
    /// moves section 3.2, however long, to before section 1.
    Move(Move),

    /// Set or clear the named paragraph style of a range of blocks
    Style(Style),

    /// Make blocks paragraphs, headings or list items
    Kind(Kind),

    /// Make a range of blocks a list, bulleted or numbered
    ///
    /// A block already in a list switches that whole list between bullets and numbers: every item
    /// beside it, but not the lists nested in them.
    List(List),

    /// Print every footnote and endnote: where it is cited, its class, its mark and its text
    Notes(Notes),

    /// Cite a new footnote, or with --endnote an endnote, holding some text
    ///
    /// Every note is numbered again, as LibreOffice numbers them, in the same undo step. The
    /// note's text is changed afterwards with type, set, erase, split and format at an address
    /// such as p12+40/p1+0, and erasing its number deletes it. Not in a table cell, whose
    /// footnotes LibreOffice does not print, nor in a Markdown document.
    Note(Note),

    /// Print every heading, its level and the address that finds it again
    Outline(Outline),

    /// Set how a span of characters looks — bold, italic, a font, a size
    ///
    /// Direct formatting, as a toolbar's B and I buttons apply it. It replaces rather than adds,
    /// so `grind text format p3` with no options makes that paragraph plain again; use --show
    /// first to read the current formatting. Named character styles are left alone (see `grind
    /// text style`).
    Format(Format),

    /// Link text to a URL or a bookmark, unlink it, or show the link that is there
    ///
    /// With a target, every character in the range links to it — formatting untouched. At a
    /// bare caret (`p3+5`) it retargets the whole link the caret touches, or with none there
    /// puts the target in as its own linked text. `--remove` unlinks the range, or the whole
    /// link at a caret. With neither, prints the link as `<range>\t<target>` — at a caret the
    /// whole link around it, over a range the one target every character agrees on.
    Link(Link),

    /// Say what a caret or a range is, and what can be done with it
    ///
    /// The kind of block it starts in, how many words and characters a range holds and how many
    /// blocks it spans, the table cell and the link it is in, a picture's description, which
    /// of bold, italic, underline, strikethrough and code are on, off or mixed, and the verbs
    /// that apply, most likely first.
    Inspect(Inspect),

    /// Check the document for problems
    ///
    /// A skipped heading level, a link to a bookmark that does not exist, a style name the
    /// document never declares, and anything a `.grind` of it would leave out. Nothing is written.
    /// Exits with status 4 when it finds an error.
    Lint(Lint),

    /// Print every block carrying a style of its own — why one paragraph looks different from the
    /// others
    Formatting(Formatting),

    /// Print every occurrence of some text, with the address of each
    ///
    /// Footnotes and endnotes are searched too: a hit in one is addressed as the place of its
    /// number, a slash and the place in the note (p12+40/p1+3), as `type` and `get` take it.
    Find(Find),

    /// Replace every occurrence of some text, in footnotes and endnotes too
    Replace(Replace),

    /// Print every misspelt word, with its address
    ///
    /// Footnotes and endnotes cited in the blocks are checked too, a word in one addressed as
    /// p12+40/p1+3: the place of its number, a slash, and the place in the note.
    /// A word any of the dictionaries knows is accepted, unless --language names one, which is
    /// then the only one checked. Suggestions come from the document's own language — the one it
    /// states, else the one whose dictionary knows most of its words — which is printed to stderr.
    /// Words in your personal dictionary ($XDG_CONFIG_HOME/grind/words, one per line) are
    /// accepted; --add puts one there. Nothing is written to the document.
    Spell(Spell),

    /// Print what the grammar checker finds, one finding a line
    ///
    /// Each line is where the finding starts, its rule, its kind (grammar, punctuation,
    /// typography or style), the text it covers, what is wrong, and what it might be instead.
    /// `grind text correct` takes the address, the covered text and a replacement. Footnotes and
    /// endnotes cited in the blocks are checked too, a finding in one addressed as p12+40/p1+3.
    /// Each
    /// paragraph is checked in the language the document states, else the one its common words
    /// suggest. Nothing is written to the document.
    Grammar(Grammar),

    /// Replace one misspelt word — what picking a suggestion does
    ///
    /// The word is named as well as placed, so a correction aimed at text that has since
    /// changed is refused rather than overwriting whatever is there now. Keeps the word's
    /// formatting; one undo step.
    Correct(Correct),

    /// Put a bookmark on a block, list them, or delete one
    ///
    /// A bookmark moves with the text, so #intro keeps meaning the same place after an edit above
    /// it.
    Name(Name),

    /// Count blocks, headings, words and characters
    Words(Words),

    /// Insert a table of contents, or update the ones there are
    ///
    /// With an address, a table of contents goes before that block: a title, then every heading
    /// down to --levels, each with the number of the page it is printed on and a link to it.
    /// Without one, every table of contents in the document is made again from its headings as
    /// they are now. `export-pdf`, `preview` and `pages` bring the page numbers up to date
    /// without saving.
    Contents(Contents),
}

#[derive(Args)]
pub(crate) struct Import {
    /// The Word document to read
    pub(crate) input: PathBuf,
    /// Where to write the ODF document: .odt for a package, anything else (.fodt by
    /// convention) for one flat XML file
    pub(crate) output: PathBuf,
    /// Overwrite the output if it already exists
    #[arg(long)]
    pub(crate) force: bool,
    /// Fail with status 4, and write nothing, if the conversion lost anything at all. The
    /// report is printed either way, so it says what.
    #[arg(long)]
    pub(crate) strict: bool,
}

#[derive(Args)]
pub(crate) struct New {
    pub(crate) file: PathBuf,
    /// Overwrite the file if it already exists
    #[arg(long)]
    pub(crate) force: bool,
    /// Start from a ready-made document rather than an empty page: letter or meeting-notes
    #[arg(long, value_name = "STARTER", value_parser = text_starter)]
    pub(crate) from: Option<&'static grind_open::Starter>,
}

#[derive(Args)]
pub(crate) struct View {
    pub(crate) file: PathBuf,
    /// Blocks to print, e.g. p2 or p2:p9; defaults to the whole document
    pub(crate) range: Option<String>,
    /// Prefix each line with its address and kind
    #[arg(long)]
    pub(crate) marks: bool,
    /// Show where each bookmark sits, inline
    ///
    /// A bookmark adds no characters, so nothing in the text shows it otherwise. Cannot be
    /// combined with --width.
    #[arg(long, conflicts_with = "width")]
    pub(crate) names: bool,
    /// Wrap at this many characters
    #[arg(long, value_name = "COLUMNS")]
    pub(crate) width: Option<u32>,
}

#[derive(Args)]
pub(crate) struct Caret {
    pub(crate) file: PathBuf,
    /// Where the caret is now, e.g. p3+12, #intro+5 or §2.1
    pub(crate) at: String,
    /// Move down this many lines (negative moves up)
    #[arg(long, allow_negative_numbers = true, value_name = "LINES")]
    pub(crate) down: Option<i32>,
    /// Move to the start of the caret's own line
    #[arg(long, conflicts_with_all = ["down", "end"])]
    pub(crate) home: bool,
    /// Move to the end of the caret's own line
    #[arg(long, conflicts_with_all = ["down", "home"])]
    pub(crate) end: bool,
    /// Wrap at this many characters; without it the block is one line
    #[arg(long, value_name = "COLUMNS", default_value = "0")]
    pub(crate) width: u32,
}

#[derive(Args)]
pub(crate) struct Get {
    pub(crate) file: PathBuf,
    /// Block address, e.g. p3, #intro or §2.1
    pub(crate) at: String,
}

#[derive(Args)]
pub(crate) struct Set {
    pub(crate) file: PathBuf,
    /// Block address, e.g. p3, #intro or §2.1
    pub(crate) at: String,
    /// The new text; "-" reads it from stdin
    #[arg(allow_hyphen_values = true)]
    pub(crate) text: String,
}

#[derive(Args)]
pub(crate) struct Type {
    pub(crate) file: PathBuf,
    /// Where it goes, e.g. p3+12 — an address with no offset means the front of its block
    pub(crate) at: String,
    /// The text; "-" reads it from stdin
    #[arg(allow_hyphen_values = true)]
    pub(crate) text: String,
    /// Read **bold**, *italic*, __underline__, ~~struck~~, `code`, "# " and ``` as they land,
    /// and set quotes, -- and ... as the paragraph's language writes them, as typing does
    #[arg(long)]
    pub(crate) markdown: bool,
}

#[derive(Args)]
pub(crate) struct Table {
    pub(crate) file: PathBuf,
    /// Where it goes, e.g. p3 — omit to append to the end of the document
    pub(crate) at: Option<String>,
    /// Print the table at the address instead of inserting one
    #[arg(long, conflicts_with_all = ["rows", "columns", "name", "after", "cells"])]
    pub(crate) show: bool,
    /// Insert after the address rather than before it
    #[arg(long)]
    pub(crate) after: bool,
    /// How many rows
    #[arg(long, default_value_t = 2)]
    pub(crate) rows: u32,
    /// How many columns
    #[arg(long, default_value_t = 2)]
    pub(crate) columns: u32,
    /// The table's name, which is its identity; generated when omitted
    #[arg(long)]
    pub(crate) name: Option<String>,
    /// What the cells hold, in place of --rows and --columns: tab-separated rows, one per
    /// line, or an HTML table; "-" reads them from stdin
    #[arg(long, allow_hyphen_values = true, conflicts_with_all = ["rows", "columns"])]
    pub(crate) cells: Option<String>,
}

#[derive(Args)]
pub(crate) struct TableHeader {
    pub(crate) file: PathBuf,
    /// Any block in the table, e.g. p12
    pub(crate) at: String,
    /// How many rows from the top
    #[arg(default_value_t = 1)]
    pub(crate) rows: u32,
}

#[derive(Args)]
pub(crate) struct TableWidth {
    pub(crate) file: PathBuf,
    /// Any block in the table, e.g. p12
    pub(crate) at: String,
    /// Which column, counting from 1
    #[arg(requires = "width", value_parser = clap::value_parser!(u32).range(1..))]
    pub(crate) column: Option<u32>,
    /// Its new width, e.g. 3cm
    pub(crate) width: Option<String>,
    /// Make the columns equally wide
    #[arg(long, conflicts_with = "column")]
    pub(crate) equal: bool,
}

#[derive(Args)]
pub(crate) struct TableMerge {
    pub(crate) file: PathBuf,
    /// The first and the last cell, by a block in each, e.g. p12:p15
    pub(crate) range: String,
    /// Take away the merge the range starts in instead
    #[arg(long)]
    pub(crate) unmerge: bool,
}

#[derive(Args)]
pub(crate) struct TableInsert {
    pub(crate) file: PathBuf,
    /// A block in the table, or the first and the last of several cells, e.g. p12:p15
    pub(crate) range: String,
    /// Which side of them
    #[arg(value_enum)]
    pub(crate) side: Side,
}

#[derive(Args)]
pub(crate) struct TableDelete {
    pub(crate) file: PathBuf,
    /// A block in the table, or the first and the last of several cells, e.g. p12:p15
    pub(crate) range: String,
    #[arg(value_enum)]
    pub(crate) lines: Lines,
}

#[derive(Args)]
pub(crate) struct ImportMd {
    pub(crate) file: PathBuf,
    /// The markdown file, or - for stdin
    pub(crate) source: String,
    /// Insert before this block, e.g. p3 — omit to append to the end
    pub(crate) at: Option<String>,
    /// Insert after the address rather than before it
    #[arg(long)]
    pub(crate) after: bool,
}

#[derive(Args)]
pub(crate) struct ExportMd {
    pub(crate) file: PathBuf,
    /// A block range, e.g. p3:p9 or §2 for a whole section — omit for everything
    pub(crate) range: Option<String>,
    /// Write to this file instead of stdout
    #[arg(long)]
    pub(crate) out: Option<PathBuf>,
    /// Where the pictures go, relative to the Markdown file, e.g. pictures
    #[arg(long, value_name = "DIR", conflicts_with = "inline_images")]
    pub(crate) images_dir: Option<String>,
    /// Put the pictures in the markdown as data: URIs rather than files beside it
    #[arg(long)]
    pub(crate) inline_images: bool,
    /// For a Word document: fail with status 4, and write nothing, if anything in it did not come
    /// across
    #[arg(long)]
    pub(crate) strict: bool,
}

#[derive(Args)]
pub(crate) struct Alt {
    pub(crate) file: PathBuf,
    /// The picture's position, e.g. p4+0
    pub(crate) at: String,
    /// The short text (`svg:title`)
    pub(crate) title: String,
    /// The long text (`svg:desc`)
    #[arg(long)]
    pub(crate) description: Option<String>,
}

#[derive(Args)]
pub(crate) struct ResizeImage {
    pub(crate) file: PathBuf,
    /// The picture's position, e.g. p4+0
    pub(crate) at: String,
    /// Its new width, e.g. 8cm
    #[arg(long)]
    pub(crate) width: String,
    /// Its new height, e.g. 6cm
    #[arg(long)]
    pub(crate) height: String,
}

#[derive(Args)]
pub(crate) struct MoveImage {
    pub(crate) file: PathBuf,
    /// The picture's position, e.g. p4+0
    pub(crate) from: String,
    /// Where it goes, e.g. p9+12
    pub(crate) to: String,
}

#[derive(Args)]
pub(crate) struct ExportPdf {
    pub(crate) file: PathBuf,
    /// Where to write the PDF
    pub(crate) out: PathBuf,
    /// Print on this paper instead of the document's own page, e.g. a4 or a5-landscape
    #[arg(long, value_parser = paper)]
    pub(crate) paper: Option<grind_core::page::PageGeometry>,
    /// The PDF's title when the document states none (`grind meta --title` sets one) — the
    /// file name without its extension when neither does
    #[arg(long)]
    pub(crate) title: Option<String>,
    /// Use only the fonts built into grind, never the machine's: the same PDF anywhere
    #[arg(long)]
    pub(crate) bundled_fonts: bool,
    /// Leave out what the document says about itself: no title, author, subject, keywords
    /// or language, and a fixed date
    #[arg(long, conflicts_with = "title")]
    pub(crate) without_properties: bool,
    /// For a Word document: fail with status 4, and write nothing, if anything in it did not come
    /// across
    #[arg(long)]
    pub(crate) strict: bool,
}

#[derive(Args)]
pub(crate) struct Pages {
    pub(crate) file: PathBuf,
    /// Lay out on this paper instead of the document's own page, e.g. a4 or a5-landscape
    #[arg(long, value_parser = paper)]
    pub(crate) paper: Option<grind_core::page::PageGeometry>,
    /// Use only the fonts built into grind, never the machine's: the same PDF anywhere
    #[arg(long)]
    pub(crate) bundled_fonts: bool,
}

#[derive(Args)]
pub(crate) struct Locate {
    pub(crate) file: PathBuf,
    /// A caret, e.g. p3+12 — or a bare address for a block's start
    pub(crate) at: String,
    /// Lay out on this paper instead of the document's own page, e.g. a4 or a5-landscape
    #[arg(long, value_parser = paper)]
    pub(crate) paper: Option<grind_core::page::PageGeometry>,
    /// Use only the fonts built into grind, never the machine's: the same PDF anywhere
    #[arg(long)]
    pub(crate) bundled_fonts: bool,
}

#[derive(Args)]
pub(crate) struct Hit {
    pub(crate) file: PathBuf,
    /// Which page, from 1
    #[arg(long, default_value_t = 1)]
    pub(crate) page: usize,
    /// How far right of the page's left edge, in points
    pub(crate) x: f32,
    /// How far below its top edge, in points
    pub(crate) y: f32,
    /// Lay out on this paper instead of the document's own page, e.g. a4 or a5-landscape
    #[arg(long, value_parser = paper)]
    pub(crate) paper: Option<grind_core::page::PageGeometry>,
    /// Use only the fonts built into grind, never the machine's: the same PDF anywhere
    #[arg(long)]
    pub(crate) bundled_fonts: bool,
}

#[derive(Args)]
pub(crate) struct Preview {
    pub(crate) file: PathBuf,
    /// Where to write the PNG
    pub(crate) out: PathBuf,
    /// Which page, from 1
    #[arg(long, default_value_t = 1)]
    pub(crate) page: usize,
    /// Resolution in dots per inch; 96 is a screen at 100%
    #[arg(long, default_value_t = 96.0)]
    pub(crate) dpi: f32,
    /// Lay out on this paper instead of the document's own page, e.g. a4 or a5-landscape
    #[arg(long, value_parser = paper)]
    pub(crate) paper: Option<grind_core::page::PageGeometry>,
    /// Use only the fonts built into grind, never the machine's: the same PDF anywhere
    #[arg(long)]
    pub(crate) bundled_fonts: bool,
}

#[derive(Args)]
pub(crate) struct Image {
    pub(crate) file: PathBuf,
    /// Where it goes, e.g. p3+12 — an address with no offset means the front of its block
    pub(crate) at: String,
    /// The picture to embed
    #[arg(long, value_name = "PATH")]
    pub(crate) from: PathBuf,
    /// The picture's MIME type, for a format grind does not know, e.g. image/jxl
    #[arg(long, value_name = "TYPE")]
    pub(crate) mime: Option<String>,
    /// Width, e.g. 5cm
    #[arg(long)]
    pub(crate) width: Option<String>,
    /// Height, e.g. 5cm
    #[arg(long)]
    pub(crate) height: Option<String>,
    /// Replace the picture at that position instead of inserting one
    #[arg(long, conflicts_with_all = ["width", "height"])]
    pub(crate) replace: bool,
}

#[derive(Args)]
pub(crate) struct Erase {
    pub(crate) file: PathBuf,
    /// Characters, e.g. p3+12:p3+20 — a bare address is that block's whole text
    pub(crate) range: String,
}

#[derive(Args)]
pub(crate) struct Split {
    pub(crate) file: PathBuf,
    /// Where to cut, e.g. p3+12
    pub(crate) at: String,
}

#[derive(Args)]
pub(crate) struct Break {
    pub(crate) file: PathBuf,
    /// Where, e.g. p3+12 to split there, or p3 for the whole paragraph
    pub(crate) at: String,
    /// Take the page break before that paragraph away instead
    #[arg(long)]
    pub(crate) remove: bool,
}

#[derive(Args)]
pub(crate) struct PageSetup {
    pub(crate) file: PathBuf,
    /// The paper, e.g. a4 or a5-landscape
    #[arg(long, value_parser = paper)]
    pub(crate) paper: Option<grind_core::page::PageGeometry>,
    /// The longer edge across
    #[arg(long, conflicts_with = "portrait")]
    pub(crate) landscape: bool,
    /// The longer edge down
    #[arg(long)]
    pub(crate) portrait: bool,
    /// All four margins, e.g. 2cm
    #[arg(long)]
    pub(crate) margins: Option<String>,
    #[arg(long)]
    pub(crate) top: Option<String>,
    #[arg(long)]
    pub(crate) bottom: Option<String>,
    #[arg(long)]
    pub(crate) left: Option<String>,
    #[arg(long)]
    pub(crate) right: Option<String>,
}

#[derive(Args)]
pub(crate) struct Join {
    pub(crate) file: PathBuf,
    /// The first of the two, e.g. p3
    pub(crate) at: String,
}

#[derive(Args)]
pub(crate) struct Project {
    pub(crate) file: PathBuf,
    /// Print what each stretch of the text is instead: one `kind<TAB>start<TAB>end` line per
    /// token
    #[arg(long, conflicts_with = "anchors")]
    pub(crate) tokens: bool,
    /// Print where each block is instead: one `address<TAB>line<TAB>start<TAB>end` line per
    /// address
    ///
    /// A block appears once for every way it can be addressed, so one line may be several
    /// rows: p12, #bookmark and §2.1.3 can all name the same paragraph.
    #[arg(long)]
    pub(crate) anchors: bool,
    /// With --anchors, for a .grind file: positions in the file as written
    ///
    /// A .grind somebody wrote has its own comments and alignment, so its lines are not the
    /// ones `project` prints. This gives each address's place in the file itself.
    #[arg(long, requires = "anchors")]
    pub(crate) as_read: bool,
}

#[derive(Args)]
pub(crate) struct Insert {
    pub(crate) file: PathBuf,
    /// Where it goes; omit to append to the end of the document
    pub(crate) at: Option<String>,
    /// The text; "-" reads it from stdin
    #[arg(long, allow_hyphen_values = true, default_value = "")]
    pub(crate) text: String,
    /// Insert after the address rather than before it
    #[arg(long)]
    pub(crate) after: bool,
    /// Make it a heading at this outline level
    #[arg(long, value_name = "LEVEL", conflicts_with = "list")]
    pub(crate) heading: Option<u32>,
    /// Make it a list item at this nesting depth
    #[arg(long, value_name = "DEPTH", num_args = 0..=1, default_missing_value = "1")]
    pub(crate) list: Option<u32>,
    /// Number the list item rather than giving it a bullet
    #[arg(long, requires = "list")]
    pub(crate) numbered: bool,
}

#[derive(Args)]
pub(crate) struct Delete {
    pub(crate) file: PathBuf,
    /// Blocks to delete, e.g. p3 or p3:p7
    pub(crate) range: String,
}

#[derive(Args)]
pub(crate) struct Move {
    pub(crate) file: PathBuf,
    /// Blocks to move, e.g. p3:p7 — or a heading address, which moves its whole section
    pub(crate) range: String,
    /// Where they land, e.g. p1
    pub(crate) to: String,
}

#[derive(Args)]
pub(crate) struct Style {
    pub(crate) file: PathBuf,
    /// Blocks, e.g. p3 or p3:p7
    pub(crate) range: String,
    /// The style name, e.g. Heading_20_1; omit to clear
    #[arg(long)]
    pub(crate) style: Option<String>,
}

#[derive(Args)]
pub(crate) struct Kind {
    pub(crate) file: PathBuf,
    /// Blocks, e.g. p3 or p3:p7 — a heading's address is that heading alone
    pub(crate) range: String,
    /// Outline level for a heading
    #[arg(long, value_name = "LEVEL", conflicts_with = "list")]
    pub(crate) heading: Option<u32>,
    /// Nesting depth for a list item
    #[arg(long, value_name = "DEPTH", num_args = 0..=1, default_missing_value = "1")]
    pub(crate) list: Option<u32>,
    /// Number the list item rather than giving it a bullet
    #[arg(long, requires = "list")]
    pub(crate) numbered: bool,
}

#[derive(Args)]
pub(crate) struct List {
    pub(crate) file: PathBuf,
    /// Blocks, e.g. p3 or p3:p7
    pub(crate) range: String,
    /// Numbers rather than bullets
    #[arg(long)]
    pub(crate) numbered: bool,
}

#[derive(Args)]
pub(crate) struct Notes {
    pub(crate) file: PathBuf,
}

#[derive(Args)]
pub(crate) struct Note {
    pub(crate) file: PathBuf,
    /// Where its number goes, e.g. p3+12
    pub(crate) at: String,
    /// The note's text; "-" reads it from stdin
    #[arg(allow_hyphen_values = true)]
    pub(crate) text: String,
    /// An endnote, set after the text, rather than a footnote at the foot of its page
    #[arg(long)]
    pub(crate) endnote: bool,
}

#[derive(Args)]
pub(crate) struct Outline {
    pub(crate) file: PathBuf,
    /// Only headings whose text or address contains this
    #[arg(long)]
    pub(crate) filter: Option<String>,
}

#[derive(Args)]
pub(crate) struct Format {
    pub(crate) file: PathBuf,
    /// Characters, e.g. p3+12:p3+20 — or a bare address for a whole block
    pub(crate) range: String,
    /// Print the formatting of the range instead of setting any
    #[arg(long, conflicts_with_all = [
        "bold", "italic", "underline", "strike", "font", "size", "color", "background",
    ])]
    pub(crate) show: bool,
    #[arg(long)]
    pub(crate) bold: bool,
    #[arg(long)]
    pub(crate) italic: bool,
    #[arg(long)]
    pub(crate) underline: bool,
    /// Strike the text through
    #[arg(long)]
    pub(crate) strike: bool,
    /// Font family, e.g. Georgia
    #[arg(long, value_name = "FAMILY")]
    pub(crate) font: Option<String>,
    /// Font size, e.g. 14pt
    #[arg(long)]
    pub(crate) size: Option<String>,
    /// Text colour: a palette name (navy, red, silver, …) or #rrggbb
    #[arg(long, value_parser = style::color)]
    pub(crate) color: Option<String>,
    /// Highlight behind the text: a palette name, #rrggbb, or "transparent"
    #[arg(long, value_parser = style::color)]
    pub(crate) background: Option<String>,
}

#[derive(Args)]
pub(crate) struct Link {
    pub(crate) file: PathBuf,
    /// Characters, e.g. p3+12:p3+20, a bare address for a whole block, or a caret
    pub(crate) range: String,
    /// A URL, or #name for a bookmark in this document
    #[arg(conflicts_with = "remove")]
    pub(crate) target: Option<String>,
    /// Unlink the range, or the link at a caret
    #[arg(long)]
    pub(crate) remove: bool,
}

#[derive(Args)]
pub(crate) struct Inspect {
    pub(crate) file: PathBuf,
    /// A caret (p3+5), characters (p3+12:p3+20) or a bare address for a whole block
    pub(crate) range: String,
}

#[derive(Args)]
pub(crate) struct Lint {
    pub(crate) file: PathBuf,
    /// Report the house-style hints too, which are off by default
    #[arg(long)]
    pub(crate) hints: bool,
    /// Silence one rule, by id; repeatable
    #[arg(long, value_name = "RULE")]
    pub(crate) off: Vec<String>,
    /// List the rules instead of running them
    #[arg(long)]
    pub(crate) rules: bool,
}

#[derive(Args)]
pub(crate) struct Formatting {
    pub(crate) file: PathBuf,
}

#[derive(Args)]
pub(crate) struct Find {
    pub(crate) file: PathBuf,
    #[arg(allow_hyphen_values = true)]
    pub(crate) needle: String,
    /// Match `Appendix` when asked for `appendix` — what a find bar does by default
    #[arg(short, long)]
    pub(crate) ignore_case: bool,
}

#[derive(Args)]
pub(crate) struct Replace {
    pub(crate) file: PathBuf,
    #[arg(allow_hyphen_values = true)]
    pub(crate) needle: String,
    #[arg(allow_hyphen_values = true)]
    pub(crate) replacement: String,
}

#[derive(Args)]
pub(crate) struct Spell {
    #[arg(required_unless_present = "add")]
    pub(crate) file: Option<PathBuf>,
    /// Blocks to check, e.g. p3 or p3:p9 — the whole document when left out
    pub(crate) range: Option<String>,
    /// The language to check in: en, de, fr, es, it, pt or pl, or any tag of one (de-AT,
    /// en_GB.UTF-8)
    #[arg(long, value_name = "LANG")]
    pub(crate) language: Option<String>,
    /// Print what each word might have been, best first
    #[arg(long)]
    pub(crate) suggest: bool,
    /// Add a word to your own list instead of checking anything
    #[arg(long, value_name = "WORD", conflicts_with_all = ["range", "language", "suggest"])]
    pub(crate) add: Option<String>,
}

#[derive(Args)]
pub(crate) struct Grammar {
    pub(crate) file: PathBuf,
    /// Blocks to check, e.g. p3 or p3:p9 — the whole document when left out
    pub(crate) range: Option<String>,
    /// Add the style suggestions, which are off by default
    #[arg(long)]
    pub(crate) picky: bool,
}

#[derive(Args)]
pub(crate) struct Correct {
    pub(crate) file: PathBuf,
    /// Where the word starts, e.g. p3+12 — as `grind text spell` prints it
    pub(crate) at: String,
    /// The word that is there now
    pub(crate) word: String,
    /// What it should be
    pub(crate) with: String,
}

#[derive(Args)]
pub(crate) struct Name {
    pub(crate) file: PathBuf,
    /// The bookmark name; omit to list them all
    pub(crate) name: Option<String>,
    /// Where it goes
    pub(crate) at: Option<String>,
    /// Remove it instead
    #[arg(long)]
    pub(crate) delete: bool,
}

#[derive(Args)]
pub(crate) struct Words {
    pub(crate) file: PathBuf,
}

#[derive(Args)]
pub(crate) struct Contents {
    pub(crate) file: PathBuf,
    /// Where it goes, e.g. p3 — before that block
    pub(crate) at: Option<String>,
    /// How many heading levels it lists
    #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u32).range(1..=10))]
    pub(crate) levels: u32,
    /// The title above it
    #[arg(long, default_value = "Contents")]
    pub(crate) title: String,
    /// Number the pages as set in only the fonts built into grind
    #[arg(long)]
    pub(crate) bundled_fonts: bool,
}
