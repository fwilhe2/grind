// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The menu bar, as data — portable, tested on any host. The menu bar is this platform's growable
//! surface (decision 3), so it is where "follow the platform's conventions" would rot first in a
//! shell nobody here can run; `doc/macos-shell.md`'s *Conventions made mechanical* is the list of
//! tests at the foot of this file: standard items use standard selectors, no two items share a key
//! equivalent, nothing takes a shortcut the system reserves, an ellipsis means the item asks for
//! more, and the application, Window and Help menus are the ones AppKit is told about.
//!
//! An item's action is a **standard selector**, going down the responder chain where AppKit,
//! `NSDocument` and `NSDocumentController` answer most with no code here (and an unanswered one is
//! greyed by the system), or a [`Command`] — a verb of this shell's own, sent as one selector with
//! the command's index as the tag, so `app.rs` matches on [`Command`] exhaustively and a command
//! with no handler fails the build.

use grind_core::DocumentKind;
use grind_core::style::PALETTE;
use grind_sheet::ChartKind;
use grind_sheet::format::Preset;
use grind_text::markdown::Emphasis;

/// The application's name, as the menu bar, the Dock and About say it.
pub const APP_NAME: &str = "Grind";

/// The selector every [`Command`] item sends, with [`Command::tag`] as the item's tag.
pub const COMMAND_SELECTOR: &str = "performGrindCommand:";

/// A verb of this shell's own — one no standard selector already means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// A new, empty spreadsheet. Not `newDocument:`, which makes a document of the *first* type
    /// only: one application holding two kinds of document needs a New for each (decision 1).
    NewSheet,
    /// A new, empty text document.
    NewText,
    /// A new document from `grind_open::STARTERS[n]`.
    Starter(usize),
    /// The keyboard into the name box, to type a place — `g20`, `Data.B2:C9`, a defined name — and
    /// go there; ⌘L. On a page, a prompt for an address — `p12`, `#intro`, `§2.1` — since a page
    /// has no box.
    GoTo,
    /// A sheet after the last, under `App::fresh_sheet_name` — Insert ▸ Sheet, where Excel for Mac
    /// has it.
    AddSheet,
    /// The sheet showing, renamed, with every reference that named it following
    /// (`App::rename_sheet`) — Format ▸ Rename Sheet….
    RenameSheet,
    /// The sheet showing, deleted — one ⌘Z brings it back, so there is no confirmation to click
    /// through. Edit ▸ Delete Sheet.
    DeleteSheet,
    /// One of the five character emphases: on over the selection, or off where every character
    /// already has it. Bold and Italic reach a cell too; the other three are the page's, since a
    /// `CellStyle` has no strike or family of its own.
    Mark(Emphasis),
    /// A cell's alignment — one field with three answers (`grind_sheet::format::Toggle`).
    Align(Align),
    /// One indent level out (-1, ⌘[) or in (1, ⌘]) over the selected cells — whole levels, the
    /// step an imported workbook already uses (`grind_sheet::format::indented`).
    Indent(i8),
    /// `fo:wrap-option` on the selected cells.
    Wrap,
    /// One of `grind_sheet::format::ROTATIONS`, by index, over the selected cells.
    Rotate(u8),
    /// A hairline round every selected cell (`true`), or no border at all (`false`).
    Borders(bool),
    /// One of the number picker's nine formats over the selected cells.
    Number(Preset),
    /// One decimal fewer or more (`grind_sheet::format::stepped`).
    Decimals(i8),
    /// One of `numfmt::CURRENCIES`, by index — the symbol changed and a currency's own decimals
    /// and grouping kept (`grind_sheet::format::currency`).
    Currency(u8),
    /// The thousands separator on, or off where the cell has it (`grind_sheet::format::grouped`).
    Group,
    /// Spelling on a page (`doc/spelling.md`): the next misspelt word, the language, and the
    /// context menu's rows over a misspelt word.
    Spell(Spell),
    /// Grammar on a page (`doc/grammar.md`): the next finding, the switches, and the context
    /// menu's rows over a finding.
    Grammar(Grammar),
    /// The text's own colour — a [`PALETTE`] entry by index, or `None` for *Automatic*.
    TextColor(Option<u8>),
    /// A cell's fill, or a run's highlight — a [`PALETTE`] entry, or `None` for none.
    Background(Option<u8>),
    /// What the blocks the selection touches are — a paragraph, a heading, a list item.
    Block(Block),
    /// Every character or cell property off at once, and a cell's number format with them.
    ClearFormatting,
    /// The formula read-out and signature band in plain English — `Present Value(Rate: …)` for
    /// `=PV(…)` — or in the spec's spelling. On by default; a reading, never written back.
    FriendlyFormulas,
    /// The active cell's formula unfolded, a call at a time, in plain English.
    ExplainFormula,
    /// Every function with its plain-English name, the chosen one's call written into the cell —
    /// Excel for Mac's Insert ▸ Function….
    InsertFunction,
    /// The role overlay: a marker at each cell's leading edge saying what the cell is — an input,
    /// a formula, a label, a number nobody named.
    CellRoles,
    /// A triangle in the corner of each cell `App::lint` finds something wrong with.
    Findings,
    /// The name overlay: an outline round each defined name's range, or each bookmark's name
    /// beside its line on a page.
    Names,
    /// The document as its projection, in a pane beside it — ⌥⌘U, Safari's key for a page's
    /// source.
    ShowSource,
    /// The inspector beside the document, open or closed — ⌥⌘I, as in Apple's own document apps.
    ShowInspector,
    /// The page alone on the whole screen, the line being typed at its middle — ⌥⌘F.
    FocusMode,
    /// Every formula recalculated now — Excel for Mac's Calculate Now, on its key, ⌘=.
    Recalculate,
    /// Fill Down (`true`, ⌘D) or Fill Right (⌘R): the top row or the left column of the
    /// selection copied over the rest, references shifted (`grind_sheet::verbs::fill`).
    Fill(bool),
    /// Something done to the selection's rows.
    Rows(Track),
    /// Something done to the selection's columns.
    Columns(Track),
    /// Every column in use fitted to its text and every row given back to its content, as one
    /// undo step — Format ▸ Fit Content to Cells, the GNOME window's verb of the same name.
    FitAll,
    /// View ▸ Fit on Open: every spreadsheet opened fitted, shown and not written — a setting —
    /// and the one in front with it.
    FitOnOpen,
    /// View ▸ Keep These Sizes: the fit Fit on Open shows, written, one undo step per sheet.
    KeepFit,
    /// The sheet showing loses its tab, and the nearest one shown is shown — Format ▸ Hide Sheet.
    HideSheet,
    /// A hidden sheet, by name, gets its tab back — Format ▸ Show Hidden Sheet….
    ShowSheet,
    /// The rows above the active cell and the columns left of it stay put, or a freeze is lifted —
    /// View ▸ Freeze Rows and Columns.
    Freeze,
    /// Print only the selection, or the whole sheet again — File ▸ Print Only the Selection.
    PrintRange,
    /// The selection's rows, or whole columns, on every printed page, or none — File ▸ Repeat Rows
    /// on Every Page.
    PrintRepeat,
    /// The comment on the active cell, or a new one — Insert ▸ Comment on This Cell….
    Comment,
    /// The entries the active cell's list offers, in a menu under it — Insert ▸ Choose from List.
    ChooseEntry,
    /// Today's date in the active cell, or at the caret of the one being edited.
    InsertToday,
    /// A calendar under the active cell.
    PickDate,
    /// The selected cells' data bars — Format ▸ Conditional Formatting ▸ Data Bars….
    DataBars,
    /// What may be typed into the selected cells — Insert ▸ Accepted Entries….
    AcceptEntries,
    /// Where the active cell's text links to — Insert ▸ Link This Cell….
    LinkCell,
    /// The active cell's link followed, as ⌘-click does — Insert ▸ Open Link.
    FollowLink,
    /// A name for the selection — Insert ▸ Name….
    DefineName,
    /// The standard About panel, told the build's stamp (`grind_core::build_info`) — Grind ▸
    /// About Grind.
    About,
    /// Every setting, for every document — Grind ▸ Settings….
    Settings,
    /// Settings at its Languages: what the menus speak, and what spelling and grammar check.
    Languages,
    /// A delimited file read into the sheet at the active cell — File ▸ Import CSV….
    ImportCsv,
    /// What the import this document came from carried and did not — File ▸ Import Report.
    ImportReport,
    /// What the document says about itself, to read and edit — File ▸ Document Properties….
    Properties,
    /// [`Command::ImportCsv`], having first asked for options in words — `delimiter=semicolon
    /// locale=de-DE text trim` (`csv::Import::amended`) — File ▸ Import CSV with Options….
    ImportCsvWith,
    /// The sheet showing, as comma-separated values — File ▸ Export as CSV….
    ExportCsv,
    /// A markdown file read into the page before the caret's block — File ▸ Import Markdown….
    ImportMarkdown,
    /// The page as CommonMark, the selected paragraphs or all of it — File ▸ Export as
    /// Markdown….
    ExportMarkdown,
    /// The page typeset and written as a PDF (`grind_print::export`, `doc/pdf-export.md`) —
    /// File ▸ Export as PDF….
    ExportPdf,
    /// The same PDF handed to the system's print panel through PDFKit, whose preview is then the
    /// PDF itself — File ▸ Print….
    Print,
    /// The paper, how it lies and the margins, in words (`PageGeometry::set_up`) —
    /// File ▸ Page Setup….
    PageSetup,
    /// A formula worked out at the active cell without storing it — Edit ▸ Evaluate….
    Evaluate,
    /// The tape (`doc/calc.md`), kept for the session, that opens as a
    /// spreadsheet — Edit ▸ Scratch Calculator….
    ScratchCalculator,
    /// The locale the document speaks in, asked for — Format ▸ Document Locale….
    DocumentLocale,
    /// Every number spelled the document's way, one undo step — Format ▸ Normalize Number Locale.
    NormalizeLocale,
    /// A conditional-format rule over the selection — Format ▸ Conditional Formatting ▸ Add
    /// Rule…: the condition asked for, then the look, and `grind_sheet::rule::add_from_input`,
    /// the call every shell's rule editor makes (`doc/conditional-format.md` §4).
    AddRule,
    /// One of the sheet's rules chosen and taken away — Format ▸ Conditional Formatting ▸
    /// Remove Rule….
    RemoveRule,
    /// The active cell copied into every selected cell, references shifted — Edit ▸ Fill ▸
    /// Across Selection.
    FillAcross,
    /// The selection into one cell (`true`), or every merge in it taken away — Edit ▸ Merge
    /// Cells and Unmerge Cells, `App::merge`/`App::unmerge`; a document's table cells alike.
    Merge(bool),
    /// As many rows as the selection spans, above it or below it (`nav::insert`), or taken away.
    InsertRows,
    InsertRowsBelow,
    DeleteRows,
    /// The same for columns: left of the selection, right of it, or taken away.
    InsertCols,
    InsertColsRight,
    DeleteCols,
    /// Every formula in the document listed in the sidebar, searched — View ▸ Calculations….
    Calculations,
    /// What the active cell reads and what reads it, outlined on the grid and listed in the
    /// sidebar — View ▸ Trace Dependencies.
    TraceDependencies,
    /// Every formula shown in its cell rather than its value — View ▸ Formulas.
    ShowFormulas,
    /// The selection's shown values on the pasteboard, not their formulas — Edit ▸ Copy Value.
    CopyValue,
    /// The selection remembered, whose cell styles and number formats Paste Style lays on
    /// another — Format ▸ Copy Style, the name and key Pages and Numbers give it.
    CopyStyle,
    PasteStyle,
    /// Every formula in the selection dropped, its last value kept — Edit ▸ Formula to Value,
    /// LibreOffice's name for it.
    FormulaToValue,
    /// An autofilter over the selection, or off again — Edit ▸ Filter (`sheet/filter.rs`).
    Filter,
    /// The selection, or the table around the cursor, by the cursor's column, descending when
    /// `true` — Edit ▸ Sort Ascending and Sort Descending (`grind_sheet::nav::sort`).
    Sort(bool),
    /// The status bar's total on the pasteboard (`grind_sheet::inspect::copied`).
    CopyTotal,
    /// Edit ▸ Paste Special: transposed with `None`, else combined (`App::paste_operation`).
    PasteSpecial(Option<grind_sheet::clip::Operation>),
    /// Each selected column's total under the selection (`grind_sheet::inspect::insert_below`).
    InsertTotal(grind_sheet::inspect::Total),
    /// A chart of the table the selection is in, beside it — Insert ▸ Chart as the cells want,
    /// Insert ▸ Bar/Line/Pie/Area Chart as that kind (`verbs::insert_chart`'s `kind`).
    InsertChart(Option<ChartKind>),
    /// The chart Insert ▸ Chart would make, drawn in an alert with Insert and Cancel — nothing
    /// is written unless Insert is chosen (`verbs::preview_insert_chart`).
    PreviewChart,
    /// The selected paragraphs past their neighbour, up (`true`) or down — Format ▸ Paragraph ▸
    /// Move Up and Move Down.
    MoveParagraph(bool),
    /// The selected paragraphs gone — Format ▸ Paragraph ▸ Delete Paragraph.
    DeleteParagraph,
    /// A named paragraph style on the selected paragraphs, asked for — Format ▸ Paragraph ▸
    /// Style….
    ParagraphStyle,
    /// A table at the caret — Insert ▸ Table….
    InsertTable,
    /// The table at the caret's first row repeated on every page, or not — Format ▸ Repeat Header
    /// Row, ticked while one is.
    RepeatHeaderRow,
    /// The columns of the table at the caret made equally wide — Format ▸ Equal Column Widths.
    EqualColumns,
    /// A bookmark on the caret's block — Insert ▸ Bookmark….
    InsertBookmark,
    /// A new footnote, or with `true` an endnote, at the caret, its text asked for — Insert ▸
    /// Footnote… and Endnote….
    InsertNote(bool),
    /// The text of the note cited at the caret or just before it — Insert ▸ Edit Note….
    EditNote,
    /// Link the selection or edit the link at the caret, or put the address in as its own link —
    /// Insert ▸ Link… (⌘K), `App::link_here`.
    Link,
    /// Unlink the selection, or the whole link at the caret — Insert ▸ Remove Link.
    RemoveLink,
    /// A picture from a file, at the caret — Insert ▸ Picture….
    InsertPicture,
    /// The picture beside the caret's alternative text — Format ▸ Image Description…, Pages'
    /// own words for it (`describe.rs`).
    ImageDescription,
    /// The picture beside the caret given a file's in its place, its width and description kept
    /// — Format ▸ Replace Image…, Pages' words.
    ReplaceImage,
    /// Zoom In (1), Zoom Out (-1) or Actual Size (0) — `zoom.rs`.
    Zoom(i8),
    /// The welcome window back (decision 6) — Window ▸ Welcome to Grind, ⇧⌘1, where Xcode keeps
    /// its own.
    Welcome,
    /// The user guide, read-only, in a window of its own — Help ▸ Grind Help, ⌘?.
    UserGuide,
}

/// A cell alignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// What Format ▸ Row or Column does to the selection's tracks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Track {
    /// Asks for a height or a width.
    Size,
    Hide,
    Show,
    /// A column as wide as its widest text, a row given back to its content — what a
    /// double-click on a header edge does, from the menu.
    Fit,
}

/// What a grammar command does — Edit ▸ Spelling's grammar items and the page's context-menu
/// rows over a finding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grammar {
    /// Select the next grammar finding after the caret, wrapping.
    Next,
    /// *Check Grammar With Spelling* — AppKit's own name: the built-in checker on or off, a
    /// setting.
    Toggle,
    /// The checker's style suggestions on or off, remembered the same way.
    Style,
    /// The finding under the pointer's rule left alone from now on.
    Ignore,
    /// The finding under the pointer replaced by its replacement at this index.
    Correct(u8),
}

/// How many replacements the context menu offers for a grammar finding.
pub const REPLACEMENTS: u8 = 5;

/// What a spelling command does — Edit ▸ Spelling's two items and the page's context-menu rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spell {
    /// Select the next misspelt word after the caret, wrapping — *Check Document Now*, ⌘;.
    Next,
    /// *Check Spelling While Typing* — AppKit's own name for the switch: off, or back on to the
    /// last language it was on in. On a grid it is remembered, so off stays off in every
    /// spreadsheet (`doc/spelling.md`, "In a spreadsheet"); on a page it is the session's.
    Toggle,
    /// *Personal Dictionary…* — the words every spelling check accepts, listed, added to and
    /// taken from (`grind_spell::personal`, the list `grind words` keeps).
    Dictionary,
    /// The word under the pointer accepted for this session — *Ignore Spelling*.
    Ignore,
    /// The word under the pointer added to the person's own list — *Learn Spelling*.
    Learn,
    /// The word under the pointer replaced by the suggestion at this index.
    Correct(u8),
}

/// How many suggestions the context menu offers — and so how many `Spell::Correct` commands
/// there are.
pub const SUGGESTIONS: u8 = 6;

/// A block kind Format ▸ Paragraph offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    /// A paragraph wearing LibreOffice's `Title` or `Subtitle` style — the two names every page
    /// in the suite draws in a face of its own (`grind_text::look`).
    Title,
    Subtitle,
    Body,
    /// Levels 1 to 6, ODF's outline levels that every page gives a face of its own.
    Heading(u8),
    /// A list item, the list it is in switched whole.
    List {
        numbered: bool,
    },
}

/// Every block kind Format ▸ Paragraph sets, in its order.
pub const BLOCKS: [Block; 11] = [
    Block::Title,
    Block::Subtitle,
    Block::Body,
    Block::Heading(1),
    Block::Heading(2),
    Block::Heading(3),
    Block::Heading(4),
    Block::Heading(5),
    Block::Heading(6),
    Block::List { numbered: false },
    Block::List { numbered: true },
];

/// The five emphases, in the order the menu and the toolbar give them.
pub const EMPHASES: [Emphasis; 5] = [
    Emphasis::Bold,
    Emphasis::Italic,
    Emphasis::Underline,
    Emphasis::Strike,
    Emphasis::Code,
];

impl Command {
    /// Every command, in the order the menus give them — tags are positions in this.
    pub fn all() -> Vec<Command> {
        let mut all = vec![Command::NewSheet, Command::NewText];
        all.extend((0..grind_open::STARTERS.len()).map(Command::Starter));
        all.extend([
            Command::GoTo,
            Command::AddSheet,
            Command::RenameSheet,
            Command::DeleteSheet,
        ]);
        all.extend(EMPHASES.map(Command::Mark));
        all.extend([Align::Left, Align::Center, Align::Right].map(Command::Align));
        all.extend([Command::Indent(-1), Command::Indent(1)]);
        all.push(Command::Wrap);
        all.extend((0..5).map(Command::Rotate));
        all.extend([Command::Borders(true), Command::Borders(false)]);
        all.extend(Preset::ALL.map(Command::Number));
        all.extend([Command::Decimals(-1), Command::Decimals(1)]);
        all.extend([
            Command::Spell(Spell::Next),
            Command::Spell(Spell::Dictionary),
            Command::Spell(Spell::Toggle),
            Command::Spell(Spell::Ignore),
            Command::Spell(Spell::Learn),
        ]);
        all.extend((0..SUGGESTIONS).map(|i| Command::Spell(Spell::Correct(i))));
        all.extend([
            Command::Grammar(Grammar::Next),
            Command::Grammar(Grammar::Toggle),
            Command::Grammar(Grammar::Style),
            Command::Grammar(Grammar::Ignore),
        ]);
        all.extend((0..REPLACEMENTS).map(|i| Command::Grammar(Grammar::Correct(i))));
        all.extend([Command::Group]);
        all.extend((0..grind_sheet::numfmt::CURRENCIES.len() as u8).map(Command::Currency));
        let palette = || std::iter::once(None).chain((0..PALETTE.len() as u8).map(Some));
        all.extend(palette().map(Command::TextColor));
        all.extend(palette().map(Command::Background));
        all.extend(BLOCKS.map(Command::Block));
        all.push(Command::ClearFormatting);
        all.extend([
            Command::FriendlyFormulas,
            Command::ExplainFormula,
            Command::InsertFunction,
            Command::CellRoles,
            Command::Findings,
            Command::Names,
            Command::ShowSource,
            Command::ShowInspector,
            Command::FocusMode,
            Command::Welcome,
            Command::UserGuide,
            Command::Recalculate,
            Command::Fill(true),
            Command::Fill(false),
        ]);
        for track in [Track::Size, Track::Hide, Track::Show, Track::Fit] {
            all.extend([Command::Rows(track), Command::Columns(track)]);
        }
        all.extend([
            Command::FitAll,
            Command::FitOnOpen,
            Command::KeepFit,
            Command::HideSheet,
            Command::ShowSheet,
            Command::Freeze,
            Command::PrintRange,
            Command::PrintRepeat,
            Command::Comment,
            Command::ChooseEntry,
            Command::InsertToday,
            Command::PickDate,
            Command::AcceptEntries,
            Command::DataBars,
            Command::LinkCell,
            Command::FollowLink,
            Command::DefineName,
            Command::ExportCsv,
            Command::ImportCsv,
            Command::ImportCsvWith,
            Command::ImportReport,
            Command::Properties,
            Command::ImportMarkdown,
            Command::ExportMarkdown,
            Command::ExportPdf,
            Command::Print,
            Command::PageSetup,
            Command::About,
            Command::Settings,
            Command::Languages,
            Command::InsertChart(None),
            Command::InsertChart(Some(ChartKind::Bar)),
            Command::InsertChart(Some(ChartKind::Line)),
            Command::InsertChart(Some(ChartKind::Pie)),
            Command::InsertChart(Some(ChartKind::Area)),
            Command::PreviewChart,
            Command::Filter,
            Command::Sort(false),
            Command::Sort(true),
            Command::CopyTotal,
            Command::PasteSpecial(None),
            Command::PasteSpecial(Some(grind_sheet::clip::Operation::Add)),
            Command::PasteSpecial(Some(grind_sheet::clip::Operation::Subtract)),
            Command::PasteSpecial(Some(grind_sheet::clip::Operation::Multiply)),
            Command::PasteSpecial(Some(grind_sheet::clip::Operation::Divide)),
            Command::InsertTotal(grind_sheet::inspect::Total::Sum),
            Command::InsertTotal(grind_sheet::inspect::Total::Count),
            Command::InsertTotal(grind_sheet::inspect::Total::Average),
            Command::CopyValue,
            Command::CopyStyle,
            Command::PasteStyle,
            Command::FormulaToValue,
            Command::Evaluate,
            Command::ScratchCalculator,
            Command::DocumentLocale,
            Command::NormalizeLocale,
            Command::AddRule,
            Command::RemoveRule,
            Command::ShowFormulas,
            Command::FillAcross,
            Command::Merge(true),
            Command::Merge(false),
            Command::InsertRows,
            Command::InsertRowsBelow,
            Command::DeleteRows,
            Command::InsertCols,
            Command::InsertColsRight,
            Command::DeleteCols,
            Command::Calculations,
            Command::TraceDependencies,
            Command::InsertTable,
            Command::RepeatHeaderRow,
            Command::EqualColumns,
            Command::InsertBookmark,
            Command::InsertNote(false),
            Command::InsertNote(true),
            Command::EditNote,
            Command::Link,
            Command::RemoveLink,
            Command::InsertPicture,
            Command::ImageDescription,
            Command::ReplaceImage,
            Command::MoveParagraph(true),
            Command::MoveParagraph(false),
            Command::DeleteParagraph,
            Command::ParagraphStyle,
            Command::Zoom(1),
            Command::Zoom(-1),
            Command::Zoom(0),
        ]);
        all
    }

    /// Whether the command asks for more before it acts — which is what an ellipsis in its title
    /// promises, and what the tests hold the titles to.
    #[cfg(test)]
    pub fn asks(self) -> bool {
        matches!(
            self,
            Command::GoTo
                | Command::Properties
                | Command::Settings
                | Command::Languages
                | Command::RenameSheet
                | Command::ShowSheet
                | Command::InsertFunction
                | Command::Rows(Track::Size)
                | Command::Columns(Track::Size)
                | Command::Comment
                | Command::PickDate
                | Command::AcceptEntries
                | Command::DataBars
                | Command::LinkCell
                | Command::DefineName
                | Command::ExportCsv
                | Command::ImportCsv
                | Command::ImportCsvWith
                | Command::ImportMarkdown
                | Command::ExportMarkdown
                | Command::ExportPdf
                | Command::Print
                | Command::PageSetup
                | Command::InsertTable
                | Command::InsertBookmark
                | Command::InsertNote(_)
                | Command::EditNote
                | Command::Link
                | Command::InsertPicture
                | Command::ImageDescription
                | Command::ReplaceImage
                | Command::PreviewChart
                | Command::Evaluate
                | Command::ScratchCalculator
                | Command::DocumentLocale
                | Command::AddRule
                | Command::RemoveRule
                | Command::Calculations
                | Command::ParagraphStyle
                | Command::Spell(Spell::Dictionary)
        )
    }

    /// The item's tag: the command's place in [`Command::all`], so no two share one.
    pub fn tag(self) -> isize {
        Command::all()
            .iter()
            .position(|command| *command == self)
            .expect("every command is in all()") as isize
    }

    /// Whether the command's item is made at the moment a menu opens rather than read from a
    /// table — the rows over a misspelt word (`spelling.rs`), whose titles are the word's own
    /// suggestions. In no table, and so in no menu bar: the test holds them to that.
    #[cfg(test)]
    pub fn is_made_on_opening(self) -> bool {
        matches!(
            self,
            Command::Spell(Spell::Ignore | Spell::Learn | Spell::Correct(_))
                | Command::Grammar(Grammar::Ignore | Grammar::Correct(_))
        )
    }

    /// The command an item's tag names.
    pub fn from_tag(tag: isize) -> Option<Command> {
        usize::try_from(tag)
            .ok()
            .and_then(|at| Command::all().get(at).copied())
    }

    /// Whether a Markdown document can write what this does: no underline, colour, highlight,
    /// bookmark or page setup, which the core would refuse anyway.
    pub fn in_markdown(self) -> bool {
        !matches!(
            self,
            Command::Mark(Emphasis::Underline)
                | Command::TextColor(_)
                | Command::Background(_)
                | Command::InsertBookmark
                | Command::InsertNote(_)
                | Command::PageSetup
        )
    }

    /// Whether the command means anything in a document of `kind` — what greys it otherwise.
    /// The two News mean something everywhere, and every other verb belongs to one pane or,
    /// for Bold, Italic, Underline, Strikethrough, the colours and Clear, to both.
    pub fn applies(self, kind: DocumentKind) -> bool {
        let sheet = kind == DocumentKind::Spreadsheet;
        let text = kind == DocumentKind::Text;
        match self {
            Command::NewSheet
            | Command::NewText
            | Command::Starter(_)
            | Command::Welcome
            | Command::UserGuide
            | Command::About
            | Command::Settings
            | Command::Languages => true,
            Command::Names
            | Command::ImportReport
            | Command::Properties
            | Command::ShowSource
            | Command::ShowInspector
            | Command::GoTo
            | Command::Zoom(_)
            | Command::Mark(
                Emphasis::Bold | Emphasis::Italic | Emphasis::Underline | Emphasis::Strike,
            )
            | Command::TextColor(_)
            | Command::Background(_)
            | Command::ClearFormatting
            | Command::Merge(_)
            | Command::InsertRows
            | Command::InsertRowsBelow
            | Command::DeleteRows
            | Command::InsertCols
            | Command::InsertColsRight
            | Command::DeleteCols
            | Command::ExportPdf
            | Command::Print
            | Command::Spell(_) => sheet || text,
            Command::Mark(_)
            | Command::Block(_)
            | Command::InsertTable
            | Command::RepeatHeaderRow
            | Command::EqualColumns
            | Command::InsertBookmark
            | Command::InsertNote(_)
            | Command::EditNote
            | Command::Link
            | Command::RemoveLink
            | Command::InsertPicture
            | Command::ImageDescription
            | Command::ReplaceImage
            | Command::ImportMarkdown
            | Command::ExportMarkdown
            | Command::PageSetup
            | Command::MoveParagraph(_)
            | Command::DeleteParagraph
            | Command::ParagraphStyle
            | Command::FocusMode
            | Command::Grammar(_) => text,
            // A paragraph's words and a text cell's are checked alike (`doc/spelling.md`).
            // Grammar is for documents, never a spreadsheet's labels (`doc/grammar.md` §1).
            Command::AddSheet
            | Command::RenameSheet
            | Command::DeleteSheet
            | Command::Align(_)
            | Command::Indent(_)
            | Command::Wrap
            | Command::Rotate(_)
            | Command::Borders(_)
            | Command::Number(_)
            | Command::Decimals(_)
            | Command::Currency(_)
            | Command::Group
            | Command::FriendlyFormulas
            | Command::ExplainFormula
            | Command::InsertFunction
            | Command::CellRoles
            | Command::Findings
            | Command::Recalculate
            | Command::Fill(_)
            | Command::Rows(_)
            | Command::Columns(_)
            | Command::FitAll
            | Command::FitOnOpen
            | Command::KeepFit
            | Command::HideSheet
            | Command::ShowSheet
            | Command::Freeze
            | Command::PrintRange
            | Command::PrintRepeat
            | Command::Comment
            | Command::ChooseEntry
            | Command::InsertToday
            | Command::PickDate
            | Command::AcceptEntries
            | Command::DataBars
            | Command::LinkCell
            | Command::FollowLink
            | Command::DefineName
            | Command::InsertChart(_)
            | Command::PreviewChart
            | Command::Filter
            | Command::Sort(_)
            | Command::CopyTotal
            | Command::PasteSpecial(_)
            | Command::InsertTotal(_)
            | Command::CopyValue
            | Command::CopyStyle
            | Command::PasteStyle
            | Command::FormulaToValue
            | Command::Evaluate
            | Command::ScratchCalculator
            | Command::DocumentLocale
            | Command::NormalizeLocale
            | Command::AddRule
            | Command::RemoveRule
            | Command::ShowFormulas
            | Command::FillAcross
            | Command::Calculations
            | Command::TraceDependencies
            | Command::ExportCsv
            | Command::ImportCsvWith
            | Command::ImportCsv => sheet,
        }
    }
}

/// What choosing an item does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// A standard selector, sent to the first responder that answers it.
    Standard(&'static str),
    /// A standard selector whose sender's tag says which of its jobs it is — Find's
    /// `performFindPanelAction:`, whose tags are `NSFindPanelAction`'s.
    Tagged(&'static str, isize),
    Command(Command),
}

/// `NSFindPanelAction`'s values, which Edit ▸ Find's items carry as their tags — what makes
/// ⌘F, ⌘G, ⇧⌘G and ⌘E the platform's own Find in any view that answers
/// `performFindPanelAction:`.
pub mod find {
    pub const SHOW: isize = 1;
    pub const NEXT: isize = 2;
    pub const PREVIOUS: isize = 3;
    pub const USE_SELECTION: isize = 7;
}

/// The modifier keys of a key equivalent.
pub use crate::script::Mods;

/// ⌘ alone, which is most of them.
pub const CMD: Mods = Mods {
    command: true,
    shift: false,
    option: false,
    control: false,
};
pub const SHIFT_CMD: Mods = Mods { shift: true, ..CMD };
pub const OPT_CMD: Mods = Mods {
    option: true,
    ..CMD
};
/// ⌃ alone, for today's date: ⌘; is the system's spelling checker.
pub const CTRL: Mods = Mods {
    command: false,
    control: true,
    ..CMD
};
pub const CTRL_CMD: Mods = Mods {
    control: true,
    ..CMD
};

/// A key equivalent: the key, as `NSMenuItem.keyEquivalent` takes it (lower case — Shift is a
/// modifier here, never an upper-case letter), and its modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub key: &'static str,
    pub mods: Mods,
}

impl Key {
    #[cfg(test)]
    /// How the menu draws it — `⇧⌘S` — which is also how a notice spells a key (⌘, never Ctrl).
    pub fn spelled(&self) -> String {
        let mut out = String::new();
        for (on, glyph) in [
            (self.mods.control, '⌃'),
            (self.mods.option, '⌥'),
            (self.mods.shift, '⇧'),
            (self.mods.command, '⌘'),
        ] {
            if on {
                out.push(glyph);
            }
        }
        out.push_str(&self.key.to_uppercase());
        out
    }
}

/// The arrow keys as `NSEvent.h` spells them (`NSUpArrowFunctionKey` and the three after it).
const UP: &str = "\u{f700}";
pub const DOWN: &str = "\u{f701}";
const LEFT: &str = "\u{f702}";
const RIGHT: &str = "\u{f703}";

const fn key(key: &'static str, mods: Mods) -> Option<Key> {
    Some(Key { key, mods })
}

/// One row of a menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Entry {
        title: &'static str,
        key: Option<Key>,
        action: Action,
    },
    Separator,
    /// A submenu of items this table lists.
    Submenu {
        title: &'static str,
        menu: &'static Menu,
    },
}

/// Which of AppKit's own menus a menu is. Telling AppKit is what makes them work: the Window menu
/// gets the window list, Help gets Search over every item, Services fills itself, and
/// `NSDocumentController` finds Open Recent by its `clearRecentDocuments:` item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Application,
    Window,
    Help,
    Services,
    OpenRecent,
    Plain,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Menu {
    pub title: &'static str,
    pub role: Role,
    pub items: &'static [Item],
}

const fn standard(title: &'static str, key: Option<Key>, selector: &'static str) -> Item {
    Item::Entry {
        title,
        key,
        action: Action::Standard(selector),
    }
}

const fn tagged(title: &'static str, key: Option<Key>, selector: &'static str, tag: isize) -> Item {
    Item::Entry {
        title,
        key,
        action: Action::Tagged(selector, tag),
    }
}

pub const fn command(title: &'static str, key: Option<Key>, command: Command) -> Item {
    Item::Entry {
        title,
        key,
        action: Action::Command(command),
    }
}

static SERVICES: Menu = Menu {
    title: "Services",
    role: Role::Services,
    items: &[],
};

/// One item per `grind_open::STARTERS`, under its title.
static STARTERS: Menu = Menu {
    title: "New from Starter",
    role: Role::Plain,
    items: &STARTER_ITEMS,
};

static STARTER_ITEMS: [Item; grind_open::STARTERS.len()] = starter_items();

const fn starter_items() -> [Item; grind_open::STARTERS.len()] {
    let mut items = [Item::Separator; grind_open::STARTERS.len()];
    let mut at = 0;
    while at < items.len() {
        items[at] = command(grind_open::STARTERS[at].title, None, Command::Starter(at));
        at += 1;
    }
    items
}

static OPEN_RECENT: Menu = Menu {
    title: "Open Recent",
    role: Role::OpenRecent,
    items: &[standard("Clear Menu", None, "clearRecentDocuments:")],
};

static FIND: Menu = Menu {
    title: "Find",
    role: Role::Plain,
    items: &[
        tagged(
            "Find…",
            key("f", CMD),
            "performFindPanelAction:",
            find::SHOW,
        ),
        tagged(
            "Find Next",
            key("g", CMD),
            "performFindPanelAction:",
            find::NEXT,
        ),
        tagged(
            "Find Previous",
            key("g", SHIFT_CMD),
            "performFindPanelAction:",
            find::PREVIOUS,
        ),
        tagged(
            "Use Selection for Find",
            key("e", CMD),
            "performFindPanelAction:",
            find::USE_SELECTION,
        ),
    ],
};

static REVERT_TO: Menu = Menu {
    title: "Revert To",
    role: Role::Plain,
    items: &[
        standard("Last Saved Version", None, "revertDocumentToSaved:"),
        standard("Browse All Versions…", None, "browseDocumentVersions:"),
    ],
};

static FONT: Menu = Menu {
    title: "Font",
    role: Role::Plain,
    items: &[
        standard("Show Fonts", key("t", CMD), "orderFrontFontPanel:"),
        command("Bold", key("b", CMD), Command::Mark(Emphasis::Bold)),
        command("Italic", key("i", CMD), Command::Mark(Emphasis::Italic)),
        command(
            "Underline",
            key("u", CMD),
            Command::Mark(Emphasis::Underline),
        ),
        command(
            "Strikethrough",
            key("x", SHIFT_CMD),
            Command::Mark(Emphasis::Strike),
        ),
        command("Code", None, Command::Mark(Emphasis::Code)),
        Item::Separator,
        standard("Show Colors", key("c", SHIFT_CMD), "orderFrontColorPanel:"),
    ],
};

static TEXT: Menu = Menu {
    title: "Text",
    role: Role::Plain,
    items: &[
        command("Align Left", key("{", CMD), Command::Align(Align::Left)),
        command("Center", key("|", CMD), Command::Align(Align::Center)),
        command("Align Right", key("}", CMD), Command::Align(Align::Right)),
        Item::Separator,
        command("Decrease Indent", key("[", CMD), Command::Indent(-1)),
        command("Increase Indent", key("]", CMD), Command::Indent(1)),
        Item::Separator,
        command("Wrap Text", None, Command::Wrap),
        Item::Separator,
        Item::Submenu {
            title: "Rotation",
            menu: &ROTATION,
        },
    ],
};

/// `grind_sheet::format::ROTATIONS`, in its order.
static ROTATION: Menu = Menu {
    title: "Rotation",
    role: Role::Plain,
    items: &[
        command("No Rotation", None, Command::Rotate(0)),
        command("Angle Counterclockwise", None, Command::Rotate(1)),
        command("Angle Clockwise", None, Command::Rotate(2)),
        command("Rotate Text Up", None, Command::Rotate(3)),
        command("Rotate Text Down", None, Command::Rotate(4)),
    ],
};

static BORDERS: Menu = Menu {
    title: "Borders",
    role: Role::Plain,
    items: &[
        command("All Borders", None, Command::Borders(true)),
        command("No Borders", None, Command::Borders(false)),
    ],
};

static TEXT_COLOR: Menu = Menu {
    title: "Text Color",
    role: Role::Plain,
    items: &[
        command("Automatic", None, Command::TextColor(None)),
        Item::Separator,
        command("Navy", None, Command::TextColor(Some(0))),
        command("Blue", None, Command::TextColor(Some(1))),
        command("Aqua", None, Command::TextColor(Some(2))),
        command("Teal", None, Command::TextColor(Some(3))),
        command("Purple", None, Command::TextColor(Some(4))),
        command("Fuchsia", None, Command::TextColor(Some(5))),
        command("Maroon", None, Command::TextColor(Some(6))),
        command("Red", None, Command::TextColor(Some(7))),
        command("Orange", None, Command::TextColor(Some(8))),
        command("Yellow", None, Command::TextColor(Some(9))),
        command("Olive", None, Command::TextColor(Some(10))),
        command("Green", None, Command::TextColor(Some(11))),
        command("Lime", None, Command::TextColor(Some(12))),
        command("Black", None, Command::TextColor(Some(13))),
        command("Gray", None, Command::TextColor(Some(14))),
        command("Silver", None, Command::TextColor(Some(15))),
        command("White", None, Command::TextColor(Some(16))),
    ],
};

static BACKGROUND: Menu = Menu {
    title: "Background Color",
    role: Role::Plain,
    items: &[
        command("None", None, Command::Background(None)),
        Item::Separator,
        command("Navy", None, Command::Background(Some(0))),
        command("Blue", None, Command::Background(Some(1))),
        command("Aqua", None, Command::Background(Some(2))),
        command("Teal", None, Command::Background(Some(3))),
        command("Purple", None, Command::Background(Some(4))),
        command("Fuchsia", None, Command::Background(Some(5))),
        command("Maroon", None, Command::Background(Some(6))),
        command("Red", None, Command::Background(Some(7))),
        command("Orange", None, Command::Background(Some(8))),
        command("Yellow", None, Command::Background(Some(9))),
        command("Olive", None, Command::Background(Some(10))),
        command("Green", None, Command::Background(Some(11))),
        command("Lime", None, Command::Background(Some(12))),
        command("Black", None, Command::Background(Some(13))),
        command("Gray", None, Command::Background(Some(14))),
        command("Silver", None, Command::Background(Some(15))),
        command("White", None, Command::Background(Some(16))),
    ],
};

/// `numfmt::CURRENCIES` after the three the Number menu lists itself.
static CURRENCIES: Menu = Menu {
    title: "More Currencies",
    role: Role::Plain,
    items: &[
        command("Australian Dollar (AUD)", None, Command::Currency(3)),
        command("Brazilian Real (BRL)", None, Command::Currency(4)),
        command("Canadian Dollar (CAD)", None, Command::Currency(5)),
        command("Chilean Peso (CLP)", None, Command::Currency(6)),
        command("Chinese Yuan (CNY)", None, Command::Currency(7)),
        command("Colombian Peso (COP)", None, Command::Currency(8)),
        command("Czech Koruna (CZK)", None, Command::Currency(9)),
        command("Danish Krone (DKK)", None, Command::Currency(10)),
        command("Egyptian Pound (EGP)", None, Command::Currency(11)),
        command("Hong Kong Dollar (HKD)", None, Command::Currency(12)),
        command("Hungarian Forint (HUF)", None, Command::Currency(13)),
        command("Icelandic Króna (ISK)", None, Command::Currency(14)),
        command("Indian Rupee (INR)", None, Command::Currency(15)),
        command("Indonesian Rupiah (IDR)", None, Command::Currency(16)),
        command("Israeli New Shekel (ILS)", None, Command::Currency(17)),
        command("Japanese Yen (¥)", None, Command::Currency(18)),
        command("Malaysian Ringgit (MYR)", None, Command::Currency(19)),
        command("Mexican Peso (MXN)", None, Command::Currency(20)),
        command("New Zealand Dollar (NZD)", None, Command::Currency(21)),
        command("Nigerian Naira (NGN)", None, Command::Currency(22)),
        command("Norwegian Krone (NOK)", None, Command::Currency(23)),
        command("Philippine Peso (PHP)", None, Command::Currency(24)),
        command("Polish Złoty (PLN)", None, Command::Currency(25)),
        command("Romanian Leu (RON)", None, Command::Currency(26)),
        command("Saudi Riyal (SAR)", None, Command::Currency(27)),
        command("Singapore Dollar (SGD)", None, Command::Currency(28)),
        command("South African Rand (ZAR)", None, Command::Currency(29)),
        command("South Korean Won (KRW)", None, Command::Currency(30)),
        command("Swedish Krona (SEK)", None, Command::Currency(31)),
        command("Swiss Franc (CHF)", None, Command::Currency(32)),
        command("Taiwan Dollar (TWD)", None, Command::Currency(33)),
        command("Thai Baht (THB)", None, Command::Currency(34)),
        command("Turkish Lira (TRY)", None, Command::Currency(35)),
        command("UAE Dirham (AED)", None, Command::Currency(36)),
        command("Ukrainian Hryvnia (UAH)", None, Command::Currency(37)),
        command("Vietnamese Dong (VND)", None, Command::Currency(38)),
    ],
};

static NUMBER: Menu = Menu {
    title: "Number",
    role: Role::Plain,
    items: &[
        command("General", None, Command::Number(Preset::General)),
        command("Number", None, Command::Number(Preset::Number)),
        command("Percent", None, Command::Number(Preset::Percent)),
        command("Currency", None, Command::Number(Preset::Currency)),
        command("Date", None, Command::Number(Preset::Date)),
        command("Date and Time", None, Command::Number(Preset::DateTime)),
        command("Time", None, Command::Number(Preset::Time)),
        command("Duration", None, Command::Number(Preset::Duration)),
        command("Fraction", None, Command::Number(Preset::Fraction)),
        command("Boolean", None, Command::Number(Preset::Boolean)),
        command("Text", None, Command::Number(Preset::Text)),
        Item::Separator,
        command("Increase Decimals", None, Command::Decimals(1)),
        command("Decrease Decimals", None, Command::Decimals(-1)),
        command("Group Thousands", None, Command::Group),
        Item::Separator,
        command("Euro (€)", None, Command::Currency(0)),
        command("US Dollar ($)", None, Command::Currency(1)),
        command("Pound Sterling (£)", None, Command::Currency(2)),
        Item::Submenu {
            title: "More Currencies",
            menu: &CURRENCIES,
        },
        Item::Separator,
        command("Document Locale…", None, Command::DocumentLocale),
        command("Normalize Number Locale", None, Command::NormalizeLocale),
    ],
};

static CONDITIONAL: Menu = Menu {
    title: "Conditional Formatting",
    role: Role::Plain,
    items: &[
        command("Add Rule…", None, Command::AddRule),
        command("Remove Rule…", None, Command::RemoveRule),
        command("Data Bars…", None, Command::DataBars),
    ],
};

static SPELLING: Menu = Menu {
    title: "Spelling",
    role: Role::Plain,
    items: &[
        command(
            "Check Document Now",
            key(";", CMD),
            Command::Spell(Spell::Next),
        ),
        command("Languages…", None, Command::Languages),
        command(
            "Personal Dictionary…",
            None,
            Command::Spell(Spell::Dictionary),
        ),
        command(
            "Check Spelling While Typing",
            None,
            Command::Spell(Spell::Toggle),
        ),
        command(
            "Check Grammar With Spelling",
            None,
            Command::Grammar(Grammar::Toggle),
        ),
        command(
            "Grammar Style Suggestions",
            None,
            Command::Grammar(Grammar::Style),
        ),
        command(
            "Next Grammar Finding",
            key(";", OPT_CMD),
            Command::Grammar(Grammar::Next),
        ),
    ],
};

static PASTE_SPECIAL: Menu = Menu {
    title: "Paste Special",
    role: Role::Plain,
    items: &[
        command("Transposed", None, Command::PasteSpecial(None)),
        command(
            "Add",
            None,
            Command::PasteSpecial(Some(grind_sheet::clip::Operation::Add)),
        ),
        command(
            "Subtract",
            None,
            Command::PasteSpecial(Some(grind_sheet::clip::Operation::Subtract)),
        ),
        command(
            "Multiply",
            None,
            Command::PasteSpecial(Some(grind_sheet::clip::Operation::Multiply)),
        ),
        command(
            "Divide",
            None,
            Command::PasteSpecial(Some(grind_sheet::clip::Operation::Divide)),
        ),
    ],
};

static FILL: Menu = Menu {
    title: "Fill",
    role: Role::Plain,
    items: &[
        command("Down", key("d", CMD), Command::Fill(true)),
        command("Right", key("r", CMD), Command::Fill(false)),
        command("Across Selection", None, Command::FillAcross),
    ],
};

static ROW: Menu = Menu {
    title: "Row",
    role: Role::Plain,
    items: &[
        command("Height…", None, Command::Rows(Track::Size)),
        command("Fit Height to Content", None, Command::Rows(Track::Fit)),
        command("Hide", None, Command::Rows(Track::Hide)),
        command("Show", None, Command::Rows(Track::Show)),
    ],
};

static COLUMN: Menu = Menu {
    title: "Column",
    role: Role::Plain,
    items: &[
        command("Width…", None, Command::Columns(Track::Size)),
        command("Fit Width to Content", None, Command::Columns(Track::Fit)),
        command("Hide", None, Command::Columns(Track::Hide)),
        command("Show", None, Command::Columns(Track::Show)),
    ],
};

static PARAGRAPH: Menu = Menu {
    title: "Paragraph",
    role: Role::Plain,
    items: &[
        command("Title", None, Command::Block(Block::Title)),
        command("Subtitle", None, Command::Block(Block::Subtitle)),
        Item::Separator,
        command("Body", key("0", OPT_CMD), Command::Block(Block::Body)),
        command(
            "Heading 1",
            key("1", OPT_CMD),
            Command::Block(Block::Heading(1)),
        ),
        command(
            "Heading 2",
            key("2", OPT_CMD),
            Command::Block(Block::Heading(2)),
        ),
        command(
            "Heading 3",
            key("3", OPT_CMD),
            Command::Block(Block::Heading(3)),
        ),
        command(
            "Heading 4",
            key("4", OPT_CMD),
            Command::Block(Block::Heading(4)),
        ),
        command(
            "Heading 5",
            key("5", OPT_CMD),
            Command::Block(Block::Heading(5)),
        ),
        command(
            "Heading 6",
            key("6", OPT_CMD),
            Command::Block(Block::Heading(6)),
        ),
        Item::Separator,
        command(
            "Bulleted List",
            None,
            Command::Block(Block::List { numbered: false }),
        ),
        command(
            "Numbered List",
            None,
            Command::Block(Block::List { numbered: true }),
        ),
        Item::Separator,
        command("Move Up", None, Command::MoveParagraph(true)),
        command("Move Down", None, Command::MoveParagraph(false)),
        command("Delete Paragraph", None, Command::DeleteParagraph),
        Item::Separator,
        command("Style…", None, Command::ParagraphStyle),
    ],
};

/// The menu bar, left to right.
pub static MENUS: &[Menu] = &[
    Menu {
        title: APP_NAME,
        role: Role::Application,
        items: &[
            command("About Grind", None, Command::About),
            Item::Separator,
            command("Settings…", key(",", CMD), Command::Settings),
            Item::Separator,
            Item::Submenu {
                title: "Services",
                menu: &SERVICES,
            },
            Item::Separator,
            standard("Hide Grind", key("h", CMD), "hide:"),
            standard("Hide Others", key("h", OPT_CMD), "hideOtherApplications:"),
            standard("Show All", None, "unhideAllApplications:"),
            Item::Separator,
            standard("Quit Grind", key("q", CMD), "terminate:"),
        ],
    },
    Menu {
        title: "File",
        role: Role::Plain,
        items: &[
            command("New Spreadsheet", key("n", CMD), Command::NewSheet),
            command("New Text Document", key("n", OPT_CMD), Command::NewText),
            Item::Submenu {
                title: "New from Starter",
                menu: &STARTERS,
            },
            standard("Open…", key("o", CMD), "openDocument:"),
            Item::Submenu {
                title: "Open Recent",
                menu: &OPEN_RECENT,
            },
            Item::Separator,
            standard("Close", key("w", CMD), "performClose:"),
            standard("Save…", key("s", CMD), "saveDocument:"),
            standard("Duplicate", key("s", SHIFT_CMD), "duplicateDocument:"),
            standard("Rename…", None, "renameDocument:"),
            standard("Move To…", None, "moveDocument:"),
            command("Import CSV…", None, Command::ImportCsv),
            command("Import CSV with Options…", None, Command::ImportCsvWith),
            command("Export as CSV…", None, Command::ExportCsv),
            command("Import Markdown…", None, Command::ImportMarkdown),
            command("Export as Markdown…", None, Command::ExportMarkdown),
            command("Export as PDF…", None, Command::ExportPdf),
            command("Import Report", None, Command::ImportReport),
            command("Document Properties…", None, Command::Properties),
            Item::Submenu {
                title: "Revert To",
                menu: &REVERT_TO,
            },
            Item::Separator,
            command("Page Setup…", key("p", SHIFT_CMD), Command::PageSetup),
            // Where every Mac application keeps it, at the key every one uses.
            command("Print…", key("p", CMD), Command::Print),
            command("Print Only the Selection", None, Command::PrintRange),
            command("Repeat Rows on Every Page", None, Command::PrintRepeat),
        ],
    },
    Menu {
        title: "Edit",
        role: Role::Plain,
        items: &[
            standard("Undo", key("z", CMD), "undo:"),
            standard("Redo", key("z", SHIFT_CMD), "redo:"),
            Item::Separator,
            standard("Cut", key("x", CMD), "cut:"),
            standard("Copy", key("c", CMD), "copy:"),
            command("Copy Value", None, Command::CopyValue),
            standard("Paste", key("v", CMD), "paste:"),
            standard("Delete", None, "delete:"),
            standard("Select All", key("a", CMD), "selectAll:"),
            Item::Separator,
            Item::Submenu {
                title: "Find",
                menu: &FIND,
            },
            command("Go To…", key("l", CMD), Command::GoTo),
            command("Recalculate", key("=", CMD), Command::Recalculate),
            command("Filter", key("f", SHIFT_CMD), Command::Filter),
            command("Sort Ascending", None, Command::Sort(false)),
            command("Sort Descending", None, Command::Sort(true)),
            command("Copy the Selection's Total", None, Command::CopyTotal),
            command(
                "Insert Sum Below",
                None,
                Command::InsertTotal(grind_sheet::inspect::Total::Sum),
            ),
            command(
                "Insert Count Below",
                None,
                Command::InsertTotal(grind_sheet::inspect::Total::Count),
            ),
            command(
                "Insert Average Below",
                None,
                Command::InsertTotal(grind_sheet::inspect::Total::Average),
            ),
            command("Formula to Value", None, Command::FormulaToValue),
            command("Evaluate…", None, Command::Evaluate),
            command("Scratch Calculator…", None, Command::ScratchCalculator),
            Item::Submenu {
                title: "Paste Special",
                menu: &PASTE_SPECIAL,
            },
            Item::Submenu {
                title: "Fill",
                menu: &FILL,
            },
            command("Merge Cells", None, Command::Merge(true)),
            command("Unmerge Cells", None, Command::Merge(false)),
            command("Delete Rows", None, Command::DeleteRows),
            command("Delete Columns", None, Command::DeleteCols),
            Item::Separator,
            command("Delete Sheet", None, Command::DeleteSheet),
            Item::Separator,
            Item::Submenu {
                title: "Spelling",
                menu: &SPELLING,
            },
        ],
    },
    Menu {
        title: "Insert",
        role: Role::Plain,
        items: &[
            command("Insert Rows Above", key(UP, OPT_CMD), Command::InsertRows),
            command(
                "Insert Rows Below",
                key(DOWN, OPT_CMD),
                Command::InsertRowsBelow,
            ),
            command(
                "Insert Columns Left",
                key(LEFT, OPT_CMD),
                Command::InsertCols,
            ),
            command(
                "Insert Columns Right",
                key(RIGHT, OPT_CMD),
                Command::InsertColsRight,
            ),
            Item::Separator,
            command("Sheet", None, Command::AddSheet),
            command("Function…", None, Command::InsertFunction),
            command("Comment on This Cell…", None, Command::Comment),
            command("Choose from List", None, Command::ChooseEntry),
            command("Insert Today's Date", key(";", CTRL), Command::InsertToday),
            command("Pick a Date…", None, Command::PickDate),
            command("Accepted Entries…", None, Command::AcceptEntries),
            command("Link This Cell…", None, Command::LinkCell),
            command("Open Link", None, Command::FollowLink),
            command("Name…", None, Command::DefineName),
            command("Chart", None, Command::InsertChart(None)),
            command(
                "Bar Chart",
                None,
                Command::InsertChart(Some(ChartKind::Bar)),
            ),
            command(
                "Line Chart",
                None,
                Command::InsertChart(Some(ChartKind::Line)),
            ),
            command(
                "Pie Chart",
                None,
                Command::InsertChart(Some(ChartKind::Pie)),
            ),
            command(
                "Area Chart",
                None,
                Command::InsertChart(Some(ChartKind::Area)),
            ),
            command("Chart Preview…", None, Command::PreviewChart),
            Item::Separator,
            command("Table…", None, Command::InsertTable),
            command("Bookmark…", None, Command::InsertBookmark),
            command("Picture…", None, Command::InsertPicture),
            Item::Separator,
            command("Footnote…", None, Command::InsertNote(false)),
            command("Endnote…", None, Command::InsertNote(true)),
            command("Edit Note…", None, Command::EditNote),
            Item::Separator,
            command("Link…", key("k", CMD), Command::Link),
            command("Remove Link", None, Command::RemoveLink),
        ],
    },
    Menu {
        title: "Format",
        role: Role::Plain,
        items: &[
            Item::Submenu {
                title: "Font",
                menu: &FONT,
            },
            Item::Submenu {
                title: "Text",
                menu: &TEXT,
            },
            Item::Submenu {
                title: "Text Color",
                menu: &TEXT_COLOR,
            },
            Item::Submenu {
                title: "Borders",
                menu: &BORDERS,
            },
            Item::Submenu {
                title: "Background Color",
                menu: &BACKGROUND,
            },
            Item::Submenu {
                title: "Number",
                menu: &NUMBER,
            },
            Item::Submenu {
                title: "Conditional Formatting",
                menu: &CONDITIONAL,
            },
            Item::Submenu {
                title: "Paragraph",
                menu: &PARAGRAPH,
            },
            command("Image Description…", None, Command::ImageDescription),
            command("Replace Image…", None, Command::ReplaceImage),
            command("Repeat Header Row", None, Command::RepeatHeaderRow),
            command("Equal Column Widths", None, Command::EqualColumns),
            Item::Submenu {
                title: "Row",
                menu: &ROW,
            },
            Item::Submenu {
                title: "Column",
                menu: &COLUMN,
            },
            command("Fit Content to Cells", None, Command::FitAll),
            Item::Separator,
            command("Copy Style", key("c", OPT_CMD), Command::CopyStyle),
            command("Paste Style", key("v", OPT_CMD), Command::PasteStyle),
            command("Clear Formatting", None, Command::ClearFormatting),
            Item::Separator,
            command("Rename Sheet…", None, Command::RenameSheet),
            command("Hide Sheet", None, Command::HideSheet),
            command("Show Hidden Sheet…", None, Command::ShowSheet),
        ],
    },
    Menu {
        title: "View",
        role: Role::Plain,
        items: &[
            standard("Show Toolbar", None, "toggleToolbarShown:"),
            standard(
                "Customize Toolbar…",
                None,
                "runToolbarCustomizationPalette:",
            ),
            standard("Show Sidebar", key("s", CTRL_CMD), "toggleSidebar:"),
            command("Show Inspector", key("i", OPT_CMD), Command::ShowInspector),
            Item::Separator,
            command("Friendly Formulas", None, Command::FriendlyFormulas),
            command("Explain Formula", None, Command::ExplainFormula),
            Item::Separator,
            command("Formulas", key("`", CTRL_CMD), Command::ShowFormulas),
            command("Calculations…", None, Command::Calculations),
            command("Trace Dependencies", None, Command::TraceDependencies),
            command("Cell Roles", None, Command::CellRoles),
            command("Mark Cells with Findings", None, Command::Findings),
            command("Names", None, Command::Names),
            command("Show Source", key("u", OPT_CMD), Command::ShowSource),
            command("Focus Mode", key("f", OPT_CMD), Command::FocusMode),
            Item::Separator,
            command("Freeze Rows and Columns", None, Command::Freeze),
            command("Fit on Open", None, Command::FitOnOpen),
            command("Keep These Sizes", None, Command::KeepFit),
            Item::Separator,
            command("Zoom In", key("+", CMD), Command::Zoom(1)),
            command("Zoom Out", key("-", CMD), Command::Zoom(-1)),
            command("Actual Size", key("0", CMD), Command::Zoom(0)),
            Item::Separator,
            standard("Enter Full Screen", key("f", CTRL_CMD), "toggleFullScreen:"),
        ],
    },
    Menu {
        title: "Window",
        role: Role::Window,
        items: &[
            standard("Minimize", key("m", CMD), "performMiniaturize:"),
            standard("Zoom", None, "performZoom:"),
            Item::Separator,
            standard("Bring All to Front", None, "arrangeInFront:"),
            Item::Separator,
            command("Welcome to Grind", key("1", SHIFT_CMD), Command::Welcome),
        ],
    },
    Menu {
        title: "Help",
        role: Role::Help,
        items: &[command("Grind Help", key("?", CMD), Command::UserGuide)],
    },
];

/// The grid's context menu: the clipboard, the cell's two toggles, the colours, Clear, the rows and
/// columns, and what the cell is: its function and its dependencies. Every
/// row is a menu-bar item with the same title and action, which a test holds.
pub static GRID_CONTEXT: Menu = Menu {
    title: "Cells",
    role: Role::Plain,
    items: &[
        standard("Cut", key("x", CMD), "cut:"),
        standard("Copy", key("c", CMD), "copy:"),
        standard("Paste", key("v", CMD), "paste:"),
        standard("Delete", None, "delete:"),
        Item::Separator,
        command("Bold", key("b", CMD), Command::Mark(Emphasis::Bold)),
        command("Italic", key("i", CMD), Command::Mark(Emphasis::Italic)),
        Item::Submenu {
            title: "Background Color",
            menu: &BACKGROUND,
        },
        command("Clear Formatting", None, Command::ClearFormatting),
        Item::Separator,
        command("Insert Rows Above", key(UP, OPT_CMD), Command::InsertRows),
        command(
            "Insert Rows Below",
            key(DOWN, OPT_CMD),
            Command::InsertRowsBelow,
        ),
        command(
            "Insert Columns Left",
            key(LEFT, OPT_CMD),
            Command::InsertCols,
        ),
        command(
            "Insert Columns Right",
            key(RIGHT, OPT_CMD),
            Command::InsertColsRight,
        ),
        Item::Separator,
        command("Comment on This Cell…", None, Command::Comment),
        command("Choose from List", None, Command::ChooseEntry),
        command("Insert Today's Date", key(";", CTRL), Command::InsertToday),
        command("Pick a Date…", None, Command::PickDate),
        command("Accepted Entries…", None, Command::AcceptEntries),
        command("Data Bars…", None, Command::DataBars),
        command("Link This Cell…", None, Command::LinkCell),
        command("Open Link", None, Command::FollowLink),
        command("Function…", None, Command::InsertFunction),
        command("Trace Dependencies", None, Command::TraceDependencies),
    ],
};

/// The row numbers' context menu, over the rows selected.
pub static ROW_CONTEXT: Menu = Menu {
    title: "Rows",
    role: Role::Plain,
    items: &[
        standard("Cut", key("x", CMD), "cut:"),
        standard("Copy", key("c", CMD), "copy:"),
        standard("Paste", key("v", CMD), "paste:"),
        standard("Delete", None, "delete:"),
        Item::Separator,
        command("Insert Rows Above", key(UP, OPT_CMD), Command::InsertRows),
        command(
            "Insert Rows Below",
            key(DOWN, OPT_CMD),
            Command::InsertRowsBelow,
        ),
        command("Delete Rows", None, Command::DeleteRows),
        Item::Separator,
        command("Height…", None, Command::Rows(Track::Size)),
        command("Fit Height to Content", None, Command::Rows(Track::Fit)),
        command("Hide", None, Command::Rows(Track::Hide)),
        command("Show", None, Command::Rows(Track::Show)),
    ],
};

/// The column letters' context menu, over the columns selected.
pub static COLUMN_CONTEXT: Menu = Menu {
    title: "Columns",
    role: Role::Plain,
    items: &[
        standard("Cut", key("x", CMD), "cut:"),
        standard("Copy", key("c", CMD), "copy:"),
        standard("Paste", key("v", CMD), "paste:"),
        standard("Delete", None, "delete:"),
        Item::Separator,
        command(
            "Insert Columns Left",
            key(LEFT, OPT_CMD),
            Command::InsertCols,
        ),
        command(
            "Insert Columns Right",
            key(RIGHT, OPT_CMD),
            Command::InsertColsRight,
        ),
        command("Delete Columns", None, Command::DeleteCols),
        Item::Separator,
        command("Width…", None, Command::Columns(Track::Size)),
        command("Fit Width to Content", None, Command::Columns(Track::Fit)),
        command("Hide", None, Command::Columns(Track::Hide)),
        command("Show", None, Command::Columns(Track::Show)),
        Item::Separator,
        command("Data Bars…", None, Command::DataBars),
    ],
};

/// The page's context menu: the clipboard, the three emphases a person reaches for, what the
/// paragraph is, and Clear.
pub static PAGE_CONTEXT: Menu = Menu {
    title: "Text",
    role: Role::Plain,
    items: &[
        standard("Cut", key("x", CMD), "cut:"),
        standard("Copy", key("c", CMD), "copy:"),
        standard("Paste", key("v", CMD), "paste:"),
        Item::Separator,
        command("Bold", key("b", CMD), Command::Mark(Emphasis::Bold)),
        command("Italic", key("i", CMD), Command::Mark(Emphasis::Italic)),
        command(
            "Underline",
            key("u", CMD),
            Command::Mark(Emphasis::Underline),
        ),
        Item::Submenu {
            title: "Paragraph",
            menu: &PARAGRAPH,
        },
        command("Image Description…", None, Command::ImageDescription),
        command("Replace Image…", None, Command::ReplaceImage),
        command("Repeat Header Row", None, Command::RepeatHeaderRow),
        command("Equal Column Widths", None, Command::EqualColumns),
        command("Merge Cells", None, Command::Merge(true)),
        command("Unmerge Cells", None, Command::Merge(false)),
        command("Insert Rows Above", key(UP, OPT_CMD), Command::InsertRows),
        command(
            "Insert Rows Below",
            key(DOWN, OPT_CMD),
            Command::InsertRowsBelow,
        ),
        command(
            "Insert Columns Left",
            key(LEFT, OPT_CMD),
            Command::InsertCols,
        ),
        command(
            "Insert Columns Right",
            key(RIGHT, OPT_CMD),
            Command::InsertColsRight,
        ),
        command("Delete Rows", None, Command::DeleteRows),
        command("Delete Columns", None, Command::DeleteCols),
        command("Link…", key("k", CMD), Command::Link),
        command("Clear Formatting", None, Command::ClearFormatting),
    ],
};

/// Every item in `menus` and their submenus, depth first.
#[cfg(test)]
pub fn every_item(menus: &'static [Menu]) -> Vec<&'static Item> {
    fn walk(menu: &'static Menu, out: &mut Vec<&'static Item>) {
        for item in menu.items {
            out.push(item);
            if let Item::Submenu { menu, .. } = item {
                walk(menu, out);
            }
        }
    }
    let mut out = Vec::new();
    for menu in menus {
        walk(menu, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// The AppKit selectors this table may name, as `NSResponder`, `NSApplication`, `NSWindow`,
    /// `NSDocument` and `NSDocumentController` declare them. A selector outside this list is a
    /// typo until proved otherwise: a misspelt one is just a grey item.
    const KNOWN: &[&str] = &[
        "orderFrontStandardAboutPanel:",
        "hide:",
        "hideOtherApplications:",
        "unhideAllApplications:",
        "terminate:",
        "openDocument:",
        "clearRecentDocuments:",
        "performClose:",
        "saveDocument:",
        "saveDocumentAs:",
        "duplicateDocument:",
        "renameDocument:",
        "moveDocument:",
        "revertDocumentToSaved:",
        "browseDocumentVersions:",
        "undo:",
        "redo:",
        "cut:",
        "copy:",
        "paste:",
        "delete:",
        "selectAll:",
        "performFindPanelAction:",
        "orderFrontFontPanel:",
        "orderFrontColorPanel:",
        "toggleToolbarShown:",
        "runToolbarCustomizationPalette:",
        "toggleSidebar:",
        "toggleFullScreen:",
        "performMiniaturize:",
        "performZoom:",
        "arrangeInFront:",
        "showHelp:",
    ];

    /// The shortcuts the system keeps for itself, and which standard selector may carry each —
    /// `None` when no application item may take it at all.
    fn reserved() -> Vec<(Key, Option<&'static str>)> {
        let k = |key, mods| Key { key, mods };
        vec![
            (k(" ", CMD), None),
            (k("\t", CMD), None),
            (k("`", CMD), None),
            (k("h", CMD), Some("hide:")),
            (k("h", OPT_CMD), Some("hideOtherApplications:")),
            (k("m", CMD), Some("performMiniaturize:")),
            (k("q", CMD), Some("terminate:")),
            (k("q", CTRL_CMD), None),
            (k("\u{1b}", OPT_CMD), None),
            (k("3", SHIFT_CMD), None),
            (k("4", SHIFT_CMD), None),
            (k("5", SHIFT_CMD), None),
            (k(" ", CTRL_CMD), None),
            (k("f", CTRL_CMD), Some("toggleFullScreen:")),
        ]
    }

    fn entries() -> Vec<(&'static str, Option<Key>, Action)> {
        every_item(MENUS)
            .into_iter()
            .filter_map(|item| match item {
                Item::Entry { title, key, action } => Some((*title, *key, *action)),
                _ => None,
            })
            .collect()
    }

    /// File ▸ New from Starter is `grind_open::STARTERS`, one item each, under its title.
    #[test]
    fn the_starter_items_are_the_starters() {
        assert_eq!(STARTERS.items.len(), grind_open::STARTERS.len());
        for (at, (item, starter)) in STARTERS.items.iter().zip(&grind_open::STARTERS).enumerate() {
            let Item::Entry { title, action, .. } = item else {
                panic!("{item:?}");
            };
            assert!(title.eq_ignore_ascii_case(starter.title), "{title}");
            assert_eq!(*action, Action::Command(Command::Starter(at)));
        }
    }

    #[test]
    fn every_standard_item_names_a_standard_selector() {
        for (title, _, action) in entries() {
            if let Action::Standard(selector) | Action::Tagged(selector, _) = action {
                assert!(KNOWN.contains(&selector), "{title}: {selector}");
                assert!(selector.ends_with(':'), "{title}: an action takes a sender");
            }
        }
    }

    /// Grammar's rows sit under Edit ▸ Spelling, by AppKit's own name for the switch, and mean
    /// something only on a page (`doc/grammar.md`).
    #[test]
    fn grammar_has_its_rows_in_the_spelling_menu_for_text_alone() {
        let items = entries();
        for (title, command) in [
            (
                "Check Grammar With Spelling",
                Command::Grammar(Grammar::Toggle),
            ),
            (
                "Grammar Style Suggestions",
                Command::Grammar(Grammar::Style),
            ),
            ("Next Grammar Finding", Command::Grammar(Grammar::Next)),
        ] {
            assert!(
                items
                    .iter()
                    .any(|(t, _, a)| *t == title && *a == Action::Command(command)),
                "{title}"
            );
            assert!(command.applies(DocumentKind::Text));
            assert!(!command.applies(DocumentKind::Spreadsheet));
        }
        assert!(Command::Grammar(Grammar::Correct(0)).is_made_on_opening());
        assert!(Command::Grammar(Grammar::Ignore).is_made_on_opening());
    }

    #[test]
    fn every_command_is_in_exactly_one_menu() {
        let items = entries();
        for command in Command::all() {
            let count = items
                .iter()
                .filter(|(_, _, action)| *action == Action::Command(command))
                .count();
            let tables = usize::from(!command.is_made_on_opening());
            assert_eq!(count, tables, "{command:?}");
            assert_eq!(Command::from_tag(command.tag()), Some(command));
        }
        assert_eq!(Command::from_tag(-1), None);
    }

    /// Every kind GNOME's chart dialog offers is an Insert item here, named for it; a chart's
    /// own menu changes one afterwards.
    #[test]
    fn every_chart_kind_is_an_item_to_insert_as() {
        let items = entries();
        for kind in ChartKind::ALL {
            let (title, _, _) = items
                .iter()
                .find(|(_, _, action)| *action == Action::Command(Command::InsertChart(Some(kind))))
                .unwrap_or_else(|| panic!("{kind:?} is in no menu"));
            assert!(title.contains(kind.name()), "{title}");
        }
    }

    #[test]
    fn no_two_items_share_a_key_equivalent() {
        let mut seen: HashMap<Key, &str> = HashMap::new();
        for (title, key, _) in entries() {
            if let Some(key) = key {
                // ⌘; is the system's spelling checker.
                let control = title == "Insert Today's Date" && key.mods.control;
                assert!(
                    key.mods.command || control,
                    "{title}: a menu shortcut uses ⌘"
                );
                assert_eq!(
                    key.key,
                    key.key.to_lowercase(),
                    "{title}: Shift is a modifier"
                );
                if let Some(other) = seen.insert(key, title) {
                    panic!("{title} and {other} both take {}", key.spelled());
                }
            }
        }
    }

    #[test]
    fn nothing_takes_a_shortcut_the_system_reserves() {
        let reserved = reserved();
        for (title, key, action) in entries() {
            let Some(key) = key else { continue };
            if let Some((_, owner)) = reserved.iter().find(|(r, _)| *r == key) {
                assert_eq!(
                    Some(action),
                    owner.map(Action::Standard),
                    "{title} takes {}, which the system keeps",
                    key.spelled()
                );
            }
        }
    }

    /// The shortcuts that are the platform's are the platform's.
    #[test]
    fn the_platforms_shortcuts_mean_what_they_mean_everywhere() {
        let key_of = |action: Action| {
            entries()
                .into_iter()
                .find(|(_, _, a)| *a == action)
                .and_then(|(_, key, _)| key)
                .map(|key| key.spelled())
        };
        for (action, spelled) in [
            (Action::Command(Command::NewSheet), "⌘N"),
            (Action::Standard("openDocument:"), "⌘O"),
            (Action::Standard("saveDocument:"), "⌘S"),
            (Action::Standard("duplicateDocument:"), "⇧⌘S"),
            (Action::Command(Command::Print), "⌘P"),
            (Action::Standard("performClose:"), "⌘W"),
            (Action::Standard("undo:"), "⌘Z"),
            (Action::Standard("redo:"), "⇧⌘Z"),
            (Action::Standard("copy:"), "⌘C"),
            (Action::Standard("toggleSidebar:"), "⌃⌘S"),
            (Action::Command(Command::Mark(Emphasis::Bold)), "⌘B"),
            (Action::Command(Command::Mark(Emphasis::Italic)), "⌘I"),
            (Action::Command(Command::Mark(Emphasis::Underline)), "⌘U"),
            (Action::Standard("orderFrontFontPanel:"), "⌘T"),
            (Action::Standard("orderFrontColorPanel:"), "⇧⌘C"),
            (Action::Command(Command::ShowSource), "⌥⌘U"),
            (Action::Command(Command::ShowInspector), "⌥⌘I"),
            (Action::Command(Command::FocusMode), "⌥⌘F"),
            (Action::Tagged("performFindPanelAction:", find::SHOW), "⌘F"),
            (Action::Tagged("performFindPanelAction:", find::NEXT), "⌘G"),
            (
                Action::Tagged("performFindPanelAction:", find::PREVIOUS),
                "⇧⌘G",
            ),
            (
                Action::Tagged("performFindPanelAction:", find::USE_SELECTION),
                "⌘E",
            ),
        ] {
            assert_eq!(key_of(action).as_deref(), Some(spelled), "{action:?}");
        }
    }

    /// An ellipsis says the item asks for more before it acts — and nothing else does.
    #[test]
    fn an_ellipsis_means_the_item_asks_for_more() {
        const ASKS: &[&str] = &[
            "openDocument:",
            "saveDocument:",
            "renameDocument:",
            "moveDocument:",
            "browseDocumentVersions:",
            "runToolbarCustomizationPalette:",
        ];
        for (title, _, action) in entries() {
            let asks = match action {
                Action::Standard(selector) => ASKS.contains(&selector),
                // Find… opens the bar that asks; the others act on the word already there.
                Action::Tagged(_, tag) => tag == find::SHOW,
                Action::Command(command) => command.asks(),
            };
            assert_eq!(title.ends_with('…'), asks, "{title}");
            assert!(
                !title.ends_with("..."),
                "{title}: an ellipsis, not three dots"
            );
            assert!(title.starts_with(char::is_uppercase), "{title}");
        }
    }

    #[test]
    fn the_application_window_and_help_menus_are_where_appkit_expects_them() {
        let roles: Vec<Role> = MENUS.iter().map(|menu| menu.role).collect();
        assert_eq!(roles.first(), Some(&Role::Application));
        assert_eq!(roles.last(), Some(&Role::Help));
        assert_eq!(roles[roles.len() - 2], Role::Window);
        for role in [Role::Application, Role::Window, Role::Help] {
            assert_eq!(roles.iter().filter(|r| **r == role).count(), 1, "{role:?}");
        }
        assert_eq!(MENUS[0].title, APP_NAME);
    }

    /// `NSDocumentController` finds Open Recent by the one item it owns.
    #[test]
    fn open_recent_carries_the_item_the_document_controller_looks_for() {
        assert!(OPEN_RECENT.items.iter().any(|item| matches!(
            item,
            Item::Entry {
                action: Action::Standard("clearRecentDocuments:"),
                ..
            }
        )));
    }

    #[test]
    fn a_key_is_spelled_the_mac_way() {
        assert_eq!(
            Key {
                key: "s",
                mods: SHIFT_CMD
            }
            .spelled(),
            "⇧⌘S"
        );
        assert_eq!(
            Key {
                key: "f",
                mods: CTRL_CMD
            }
            .spelled(),
            "⌃⌘F"
        );
    }
    /// The colour menus are the palette, in its order, under its own names — what `grind sheet
    /// style --color navy` and every other shell's swatch call them — after the one that sets
    /// none.
    #[test]
    fn the_colour_menus_are_the_palette() {
        for (menu, ctor) in [
            (&TEXT_COLOR, Command::TextColor as fn(Option<u8>) -> Command),
            (&BACKGROUND, Command::Background),
        ] {
            let entries: Vec<(&str, Action)> = menu
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Entry { title, action, .. } => Some((*title, *action)),
                    _ => None,
                })
                .collect();
            assert_eq!(entries.len(), PALETTE.len() + 1, "{}", menu.title);
            assert_eq!(entries[0].1, Action::Command(ctor(None)));
            for (index, ((title, action), (name, hex))) in
                entries[1..].iter().zip(PALETTE).enumerate()
            {
                assert_eq!(title.to_lowercase(), name);
                assert_eq!(grind_core::style::palette(title), Some(hex));
                assert_eq!(*action, Action::Command(ctor(Some(index as u8))));
            }
        }
    }

    /// Every verb means something in some document, and the two kinds share only what both
    /// can hold: a cell has no underline and a paragraph no number format.
    #[test]
    fn every_command_applies_somewhere_and_only_where_it_can() {
        let (sheet, text) = (DocumentKind::Spreadsheet, DocumentKind::Text);
        for command in Command::all() {
            assert!(
                command.applies(sheet) || command.applies(text),
                "{command:?}"
            );
            assert!(
                !command.applies(DocumentKind::Presentation)
                    || matches!(
                        command,
                        Command::NewSheet
                            | Command::NewText
                            | Command::Starter(_)
                            | Command::Welcome
                            | Command::UserGuide
                            | Command::About
                            | Command::Settings
                            | Command::Languages
                    )
            );
        }
        assert!(Command::Mark(Emphasis::Bold).applies(sheet));
        assert!(Command::Mark(Emphasis::Underline).applies(sheet));
        assert!(!Command::Mark(Emphasis::Code).applies(sheet));
        assert!(!Command::Number(Preset::Currency).applies(text));
        assert!(Command::Block(Block::Heading(2)).applies(text));
        assert!(Command::PageSetup.applies(text) && !Command::PageSetup.applies(sheet));
        for paper in [Command::ExportPdf, Command::Print] {
            assert!(paper.applies(text) && paper.applies(sheet), "{paper:?}");
        }
    }

    /// A context menu row is a menu-bar row: the same title for the same action, so a verb has
    /// one name whichever surface it is chosen from — and the keys shown are the bar's own.
    #[test]
    fn every_context_row_is_a_menu_bar_row() {
        let bar: Vec<(&str, Option<Key>, Action)> = entries();
        for context in [&GRID_CONTEXT, &ROW_CONTEXT, &COLUMN_CONTEXT, &PAGE_CONTEXT] {
            for item in context.items {
                match item {
                    Item::Entry { title, key, action } => assert!(
                        bar.contains(&(*title, *key, *action)),
                        "{}: {title}",
                        context.title
                    ),
                    Item::Submenu { menu, .. } => assert!(
                        every_item(MENUS)
                            .iter()
                            .any(|i| matches!(i, Item::Submenu { menu: m, .. } if std::ptr::eq(*m, *menu))),
                        "{}: a submenu the bar has",
                        context.title
                    ),
                    Item::Separator => {}
                }
            }
        }
    }

    #[test]
    fn every_currency_item_names_the_currency_it_writes() {
        let items = NUMBER.items.iter().chain(CURRENCIES.items);
        let mut listed = 0;
        for item in items {
            if let Item::Entry {
                title,
                action: Action::Command(Command::Currency(index)),
                ..
            } = item
            {
                let (symbol, name) = grind_sheet::numfmt::CURRENCIES[usize::from(*index)];
                assert_eq!(
                    title.to_lowercase(),
                    format!("{name} ({symbol})").to_lowercase()
                );
                assert_eq!(usize::from(*index), listed);
                listed += 1;
            }
        }
        assert_eq!(listed, grind_sheet::numfmt::CURRENCIES.len());
    }
}
