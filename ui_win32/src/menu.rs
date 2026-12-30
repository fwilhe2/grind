// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Every verb this shell has, as data, and the menu bar it hangs in — portable, tested on any
//! host. Decision 4 makes the menu bar this platform's growable surface: Windows draws its popups,
//! scaled, themed, with Alt-key navigation for nothing. The rule for what goes in it: **a verb
//! goes in a menu, a property of the selection on the format strip**.
//!
//! * A command's **id** comes from its position in [`Command::ALL`], never written twice, so two
//!   items cannot share a `WM_COMMAND` id.
//! * **Every command is reachable** is checked on Linux with no window; **every command has a
//!   handler** is the compiler's, as `win.rs` matches on [`Command`] exhaustively.
//!
//! The accelerators are here rather than in `sheet/keymap.rs`, being verbs; `sheet/state.rs`
//! consults this first, so Ctrl+S is Save whatever `S` would do to the grid.
//!
//! ponytail: accelerators are matched by [`accelerator`] rather than an `HACCEL` and
//! `TranslateAccelerator`. A real table would only have Windows draw the key beside the item,
//! which this file's `\t`-separated labels already spell for the menus, the context menus and
//! [`shortcuts`].

use crate::sheet::keymap::{Key, Mods};

/// One verb: anything the shell can be asked to do that is not a movement. A property of the
/// selection — alignment, a number format, bold — belongs on a format strip; the Format menu also
/// carries those, so the keyboard reaches them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// A new, empty spreadsheet — **in this window**, whichever kind it was showing; with
    /// [`Command::NewText`], the welcome screen's two choices from the File menu.
    NewSheet,
    NewText,
    /// A new document from one of `grind_open::STARTERS`, in [`Command::STARTERS`]' order.
    NewFromBudget,
    NewFromExpenses,
    NewFromLetter,
    NewFromMeeting,
    /// Back to the welcome screen ([`crate::welcome`]). Reachable rather than only initial — a
    /// welcome screen you can never return to is a splash screen — and asking the close question
    /// first, like every verb that replaces what the window shows.
    Welcome,
    Open,
    Save,
    SaveAs,
    Exit,
    Undo,
    Redo,
    /// Copy the selection to the clipboard as `CF_UNICODETEXT`, then clear it —
    /// `App::clear_shown` under a `crate::clipboard::set`.
    Cut,
    /// Copy the selection to the clipboard, formulas and all, as tab-separated
    /// `App::input_text` — `doc/windows-shell.md` decision 6.
    Copy,
    /// Fill from the clipboard at the selection's corner — `App::enter_range` under a
    /// `crate::clipboard::get_text`.
    Paste,
    /// Empty the selected cells, keeping their formatting — `App::clear_shown`.
    ClearCells,
    /// Fill Down (Ctrl+D) and Fill Right (Ctrl+R): each column's top cell, or each row's left
    /// one, copied across the rest of the selection with its relative references shifted —
    /// `grind_sheet::verbs::fill`.
    FillDown,
    FillRight,
    /// The cell the selection grew from, copied across the whole selection, references shifted —
    /// one `App::fill_shown`.
    FillAcross,
    /// The selection into one cell, or every merge in it taken away — `App::merge` and
    /// `App::unmerge` over the selection cut to the used part (`nav::target`).
    MergeCells,
    UnmergeCells,
    /// As many rows as the selection spans, above it, below it (`grind_sheet::nav::insert`) or
    /// taken away.
    InsertRows,
    InsertRowsBelow,
    DeleteRows,
    /// The selection, or the table around the cursor, ordered by the cursor's column, a heading
    /// row kept in place — `grind_sheet::nav::sort`.
    SortAscending,
    SortDescending,
    /// The status bar's total on the clipboard (`grind_sheet::inspect::copied`).
    CopyTotal,
    /// Each selected column's total under the selection (`grind_sheet::inspect::insert_below`).
    InsertSum,
    InsertCount,
    InsertAverage,
    /// Paste Special: the clipboard with its rows as columns, or its numbers combined with the
    /// cells under the selection (`App::paste_operation`).
    PasteTransposed,
    PasteAdd,
    PasteSubtract,
    PasteMultiply,
    PasteDivide,
    /// The same for columns: left of the selection, right of it, or taken away.
    InsertCols,
    InsertColsRight,
    DeleteCols,
    /// A chart of the table the selection means, placed beside it (`grind_sheet::verbs::
    /// insert_chart`), and the last chart taken away again. Drawn by `sheet/chart.rs`.
    InsertChart,
    /// The chart `InsertChart` would make, drawn in a dialog with Insert and Cancel
    /// (`verbs::preview_insert_chart`); nothing is written unless Insert is pressed.
    PreviewChart,
    DeleteChart,
    /// A chart of the table the selection means as one kind — GNOME's dialog's three buttons,
    /// as menu items (`verbs::insert_chart`'s `kind`).
    InsertBarChart,
    InsertLineChart,
    InsertPieChart,
    InsertAreaChart,
    /// The selected chart, else the last, turned into one kind (`verbs::set_chart_kind`) —
    /// checked by the kind it already is.
    ChartToBar,
    ChartToLine,
    ChartToPie,
    ChartToArea,
    /// The chart changed in words (`verbs::restyle_chart`).
    RestyleChart,
    /// The last chart's corner moved to the active cell, its size kept (`verbs::move_chart`).
    MoveChart,
    /// The chart saved as a picture, SVG or PNG (`grind_print::export_chart`).
    ExportChart,
    /// Wrap the selected cells' text at their column's width (`Toggle::Wrap`): on unless the
    /// active cell is already wrapped. The grid breaks it with `grind_core::layout::wrap` and
    /// grows the row.
    WrapText,
    /// A hairline round every selected cell, or every edge taken away (`grind_sheet::format::
    /// bordered`); the grid draws them (`look::border_strokes`).
    BordersAll,
    BordersNone,
    /// Copy the selection as it is *shown* — a formula's formatted result rather than its source
    /// (`App::value_text`), for pasting into something that is not a spreadsheet.
    CopyValue,
    /// Remember the selection, whose cell styles and number formats Paste Formatting repeats
    /// (`App::clone_formatting_shown`).
    CopyFormatting,
    PasteFormatting,
    /// Replace every formula in the selection with the value it last computed
    /// (`grind_sheet::verbs::formulas_to_values`).
    FormulaToValue,
    /// Hide or show the rows (or columns) the selection spans — `App::set_row_hidden` and
    /// `set_col_hidden` over `grind_sheet::verbs::rows`/`cols`, the call `grind sheet hide` makes.
    HideRows,
    ShowRows,
    HideColumns,
    ShowColumns,
    /// A length asked for in a prompt — `2.5cm`, `1in`, `64pt` — set on every selected row or
    /// column in one undo step: `App::set_row_height` / `set_col_width`, which check the length.
    RowHeight,
    /// Each selected column set to its widest text — measured in the font it is drawn in.
    FitColumns,
    /// Each selected row given back to its content — its own height taken away.
    FitRows,
    /// Every column in use fitted and every row given back to its content, one undo step — the
    /// GNOME window's Fit Content to Cells.
    FitSheet,
    /// Every spreadsheet opened fitted, shown and not written — a setting — and the one open
    /// now with it.
    FitOnOpen,
    /// The fit Fit on Open shows, written: one undo step per sheet.
    KeepFit,
    ColumnWidth,
    /// The comment on the active cell, or a new one, asked for in a prompt; emptied, it goes.
    Comment,
    /// The entries the active cell's list offers, in a menu under it.
    ChooseEntry,
    /// Today's date in the active cell, or at the caret of the one being edited.
    InsertToday,
    /// A calendar to pick the active cell's date from.
    PickDate,
    /// The selected cells' data bars, asked for in a prompt; emptied, none.
    DataBars,
    /// What may be typed into the selected cells, asked for in a prompt; emptied, anything.
    AcceptEntries,
    /// Where the active cell's text links to, asked for in a prompt; emptied, it is plain text.
    LinkCell,
    /// The active cell's link followed: to its cells, or with the browser (`place::follow`).
    FollowLink,
    /// A name for the selection, to use in formulas instead of its address (`App::set_name`
    /// through `grind_sheet::a1::definition`, as `grind sheet name` reads one).
    DefineName,
    /// A defined name renamed with every formula that uses it, written into every use and
    /// dropped, or just dropped — typed by name in a prompt (`App::rename_name`, `inline_name`,
    /// `clear_name`; one undo step each, except the last, which is the core's own).
    RenameName,
    InlineName,
    DeleteName,
    /// The document's own locale, asked for as a tag (`de-DE`) — how it spells its numbers
    /// (`App::set_locale`, `grind sheet locale`'s call).
    DocumentLocale,
    /// Every number spelled the document's way, one undo step (`App::normalize_locale`, `grind
    /// sheet normalize-locale`'s call).
    NormalizeLocale,
    /// Every formula in the document in a list, filtered by a word, each a jump to its cell
    /// (`App::calculations`, the GNOME window's *Find a Calculation*).
    FindCalculation,
    /// What the active cell reads and what reads it in a list, each a jump, and outlined on the
    /// grid while they are visited; on the traced cell again, the trace goes
    /// (`App::dependencies`, the GNOME window's *Trace Dependencies*).
    TraceDependencies,
    /// The tape (`doc/calc.md`): a scratch calculator over the window, kept until
    /// it closes, that opens as a spreadsheet.
    ScratchCalculator,
    /// A formula worked out at the active cell and said in the notice bar, storing nothing and
    /// making no undo step (`grind_sheet::verbs::evaluated`, `grind sheet eval`'s call).
    Evaluate,
    /// Put the caret in the name box. A menu item as well as F5, because a verb nobody can
    /// find is a verb this shell does not have.
    GoTo,
    /// Ask for a word, then select the first cell holding it at or after the cursor, across
    /// every sheet — `App::find`, whose matching rule (`grind_sheet::find`) is the one every
    /// other shell's find uses. The grid's alone: a text document has no cells.
    Find,
    /// The next or previous cell holding the word [`Command::Find`] last asked for, wrapping —
    /// `grind_sheet::find::step`.
    FindNext,
    FindPrevious,
    /// Ask what and with what, then `App::replace` in every cell of every sheet — one undo
    /// step, and a formula it would break left alone and named on the notice bar.
    Replace,
    /// Read a delimited file in at the cursor — a file dialog, then `App::import_csv` with
    /// `csv::Import::sniffed`, one undo step. The grid's alone: a text document has no cells
    /// for fields to land in.
    ImportCsv,
    /// [`Command::ImportCsv`], having first asked for options in words — `delimiter=semicolon
    /// locale=de-DE text trim` (`csv::Import::amended`), the flags `grind sheet import-csv` has.
    ImportCsvWith,
    /// Write the selection out as CSV — a save dialog whose **name** says which delimiter
    /// (`csv::Dialect::for_name`), then `App::export_csv`. The document is untouched.
    ExportCsv,
    /// Read a markdown file in before the caret's block — a file dialog, then
    /// `App::import_markdown`, one undo step. The page's alone, as CSV is the grid's.
    ImportMarkdown,
    /// Write the selected blocks, or the whole document when nothing is selected, as CommonMark
    /// (`App::export_markdown`). Nothing is stored, so the document is untouched by it.
    ExportMarkdown,
    /// The document typeset and written as a PDF (`doc/pdf-export.md`),
    /// the export's report on the notice bar. Nothing is stored.
    ExportPdf,
    /// Every page as it prints, one at a time, from the display list the PDF is written from —
    /// `dialog::page_preview` over `grind_print::raster`.
    PrintPreview,
    /// The same pages to a printer, through the system's print dialog. Windows has no API that
    /// prints a PDF, so the pages go as rasters at the printer's resolution (`doc/pdf-export.md`).
    Print,
    /// The paper, how it lies and the margins, said in words (`PageGeometry::set_up`) and set
    /// through `App::set_page`.
    PageSetup,
    Recalculate,
    /// Every function grind implements, as a list to pick from (`sheet/assist.rs`'s
    /// `function_lines`, the `grind sheet functions --long` catalog). Picking one puts `=NAME(` in
    /// the cell.
    FunctionList,
    /// The active cell's formula in full — `formula::friendly::explain`: names spelled out,
    /// arguments labelled with the parameter they fill, one per line once a call stops fitting
    /// on one. Read-only, and it never parses back (R1: the document's formula is ODF's).
    ExplainFormula,
    /// Whether the formula bar shows that same reading in place of the text that would be typed
    /// back in — `friendly::explain_inline`, and the `fx` badge says which of the two is up.
    ToggleFriendly,
    /// An autofilter over the selection (§9.4), or clear the one the sheet already has —
    /// `App::set_filter`. The on/off switch its name implies, the same shape `sheet.filter`
    /// has in the web shell and `Grid::toggle_filter` in the GTK one.
    ToggleFilter,
    /// An autofilter, alternating row shading and a name over the selection, one undo step —
    /// `App::format_table`. No dialog: fixed defaults (a header, no totals row), the same
    /// zero-prompt shape `sheet.filter` already has in the web shell.
    FormatTable,
    /// The table composite with a totals row, having asked which aggregate (`dialog::choose` over
    /// `TotalsFunction::ALL`) — a second verb, so the plain one asks nothing.
    FormatTableTotals,
    /// A conditional-format rule over the selection: the condition in a prompt, written for its
    /// first cell, then the look from `dialog::choose` over `grind_sheet::rule::Look::ALL` —
    /// `grind_sheet::rule::add_from_input` (`doc/conditional-format.md` §4).
    AddRule,
    /// The sheet's rules in `dialog::choose`, one of them taken away — `App::remove_rule`.
    RemoveRule,
    /// Format the selection as one of `numfmt::CURRENCIES` — euro, dollar, pound
    /// ([`Command::currency`]), one click each. `sheet/currency.rs` is what each writes; the
    /// active cell's currency is checked.
    CurrencyEuro,
    CurrencyDollar,
    CurrencyPound,
    /// Any of `numfmt::CURRENCIES`, asked with `dialog::choose`.
    CurrencyMore,
    /// The thousands separator turned on over the selection, or off when the active cell has it
    /// (`grind_sheet::format::grouped`) — checked by the cell.
    GroupThousands,
    /// Align the selection's text to one side of its cells, or centre it — `fo:text-align` as
    /// `start`/`center`/`end` (§16.5). The grid's, and its strip's three toggles
    /// (`sheet/format.rs`): the alignment a cell already has takes it off.
    AlignLeft,
    AlignCenter,
    AlignRight,
    /// One indent level out or in over the selection (`format::indented`) — the grid's alone,
    /// and the two buttons after the strip's alignments.
    IndentLess,
    IndentMore,
    /// One of `grind_sheet::format::ROTATIONS` from a chooser, over the selection.
    TextRotation,
    /// *Cell Background* — a cell's `fo:background-color`, over *Text Colour*'s palette. Its own
    /// verb rather than [`Command::PickHighlight`] relabelled: a run's highlight and a cell's fill
    /// are two properties sharing an attribute name, and one id with two labels is one the menu
    /// cannot spell.
    PickBackground,
    /// *Number Format* — the nine kinds `grind sheet format` takes, one click each
    /// (`sheet/format.rs`'s `KINDS`).
    NumberFormat,
    /// One decimal fewer, or more, over a number, percentage or currency — Excel's *Decrease* and
    /// *Increase Decimal* (`sheet/format.rs`'s `stepped`).
    FewerDecimals,
    MoreDecimals,
    SheetAdd,
    SheetRename,
    SheetDelete,
    /// Take the current sheet's tab away, or ask which hidden one to show.
    SheetHide,
    SheetShow,
    /// Freeze the rows above the active cell and the columns left of it, or lift a freeze.
    Freeze,
    /// Print only the selection, or the whole sheet again.
    PrintRange,
    /// The selection's rows, or whole columns, on every printed page, or none.
    PrintRepeat,
    /// Show or hide the Details pane, File Explorer's: what is selected, on the right.
    DetailsPane,
    SheetNext,
    SheetPrevious,
    /// Toggle bold, italic, underline or strikethrough across the selection, in **both panes** — a
    /// run's `CharStyle`, a cell's `CellStyle` — so Ctrl+B is bold in either. Code is the text
    /// pane's alone: a cell has no family.
    Bold,
    Italic,
    Underline,
    /// Toggle strikethrough — the fourth of `markdown::Emphasis`'s five, drawn on the strip now
    /// alongside Bold/Italic/Underline rather than left menu-and-key-only the way
    /// `grind-text-gtk`'s own bar still has it.
    Strike,
    /// Toggle the monospace family — what the `` `code` `` notation writes, and the strip's
    /// fifth toggle.
    Code,
    /// *Font* — `dialog::choose` over a curated list, `fo:font-family` verbatim.
    PickFamily,
    /// *Font Size* — `dialog::choose` over `grind_text::format::sizes`.
    PickSize,
    /// *Text Colour* — `dialog::choose` over `grind_core::style::PALETTE`.
    PickColor,
    /// *Highlight* — the same picker, writing `fo:background-color` instead.
    PickHighlight,
    /// Every property of the selection's formatting, off at once — the one-shot the toggles can
    /// only approximate, and the strip's own *Clear* button.
    ClearFormatting,
    /// The caret's block becomes a paragraph wearing the `Title` named style
    /// (`grind_text::NAMED_STYLES`).
    Title,
    Subtitle,
    /// The caret's block becomes a plain paragraph — `App::set_kind`, `BlockKind::Paragraph`.
    /// Left out of the grid's menus, the same way the three toggles above are.
    Paragraph,
    /// The caret's block becomes a heading at this level — Ctrl+1/2/3 for the common three;
    /// [`Command::BlockKindDialog`] has the deeper levels and every list depth.
    Heading1,
    Heading2,
    Heading3,
    /// The paragraphs the selection touches become a bulleted or a numbered list, or the list they
    /// are in switches (`App::set_list`).
    BulletedList,
    NumberedList,
    /// The text pane's outline dialog — every heading, jump to any of them. Left out of the
    /// grid's menus.
    Outline,
    /// Every block kind there is to author, headings past 3 and list items at every depth, as one
    /// dialog rather than a key each.
    BlockKindDialog,
    /// Insert a picture — a file dialog, then `App::insert_image`, into a paragraph of its own
    /// below the caret's block (an empty block used as it is), decoded and drawn through WIC
    /// (`image.rs`). Ctrl+Shift+I.
    InsertPicture,
    /// The picture beside the caret's alternative text — `dialog::alt_text`, then
    /// `grind_text::picture::set_alt`. On the text pane's context menu when the pointer is on a
    /// picture, as well as in Format.
    AltText,
    /// Format ▸ Replace Picture… and a picture's own menu: the picture beside the caret given a
    /// file's bytes, its width and alternative text kept (`App::replace_image`).
    ReplacePicture,
    /// Insert a table below the caret's block — a size in one prompt (`3x4`), then
    /// `grind_text::table::insert_below`, which decides where it goes and that a document never
    /// ends with one. Ctrl+Shift+T.
    InsertTable,
    /// The table at the caret's first row repeated on every page, or not
    /// (`grind_text::table::toggle_header_row`). In Format and on the text pane's context menu.
    RepeatHeaderRow,
    /// The columns of the table at the caret made equally wide.
    EqualColumns,
    /// Anchor a bookmark at the caret's block — a name, then `App::set_bookmark`. Naming one
    /// already there moves it. Switches the name overlay on, since a bookmark contributes no
    /// characters and would otherwise leave nothing on the page to say it was made.
    Bookmark,
    /// Cite a new footnote at the caret, its text asked for (`App::insert_note`).
    InsertFootnote,
    /// Cite a new endnote at the caret, its text asked for.
    InsertEndnote,
    /// Change the text of the note cited at the caret or just before it (`App::note_near`).
    EditNote,
    /// Link the selection, or edit the link the caret is on, or with neither insert the address
    /// as its own linked text (`App::link_here`); an empty answer over a link removes it. Ctrl+K.
    Link,
    /// Unlink the selection, or the whole link the caret is on.
    RemoveLink,
    /// Name the style of the paragraph the selection touches (`App::set_style`); an empty answer
    /// takes the name away. A named style is kept and never interpreted (`doc/text-core.md`).
    ParagraphStyle,
    /// Swap the paragraphs the selection touches past their neighbour, or delete them —
    /// `grind_text::blocks::shift` / `remove`, one undo step each, the Mac's Format ▸ Paragraph.
    ParagraphUp,
    ParagraphDown,
    ParagraphDelete,
    /// F11: focus mode — the text pane alone on the whole screen, the line being typed at its
    /// middle.
    FocusMode,
    /// The document as its projection — a modal list of `App::project`'s lines, opened on the line
    /// the selection or caret projects to. Both document types.
    ShowSource,
    /// Check Document — every `App::lint` finding, worst first, each row a jump. Both document
    /// types.
    CheckDocument,
    /// F7: select the next misspelt word and offer what it might have been (`doc/spelling.md`).
    NextMisspelling,
    /// Preferences at its Languages: what the menus speak, and what spelling and grammar check.
    Languages,
    /// The personal dictionary (`grind_spell::personal`): the words every spelling check
    /// accepts, listed, added to and taken from — the same list `grind words` keeps.
    PersonalDictionary,
    /// Ctrl+F7: select the next grammar finding and offer its replacements (`doc/grammar.md`).
    NextGrammarFinding,
    /// The built-in grammar checker off or on, and its style suggestions — both
    /// settings. The word processor's alone.
    ToggleGrammar,
    GrammarStyle,
    /// Shift+F7 — spelling off, or back on to the last language it was on in: LibreOffice's
    /// *Automatic Spell Checking* key. Over a spreadsheet it is remembered, so off stays off in
    /// every spreadsheet until it is turned back on (`doc/spelling.md`, "In a spreadsheet").
    ToggleSpelling,
    /// `doc/view-modes.md`'s role overlay, on or off. The grid's alone: the text pane has no
    /// `CellRole`.
    ToggleRoles,
    /// Mark each cell `App::lint` finds something wrong with, in its top-left corner; the grid's
    /// alone, like the roles.
    ToggleFindings,
    /// Show each formula cell's formula instead of what it came to — `grind sheet view --formulas`,
    /// a reading like the two overlays beside it: nothing is written.
    ToggleFormulas,
    /// The grid's zoom — a factor on every cell, 25% to 400%, never stored.
    ZoomIn,
    ZoomOut,
    ZoomReset,
    /// `doc/view-modes.md`'s name overlay, on or off — a defined name's range on the grid,
    /// `BlockView::marks`' bookmarks on the text pane (`:names`' equivalent there, since a
    /// bookmark contributes no characters of its own). Both document types.
    ToggleNames,
    /// The full report of the import this document came from, in a read-only box — greyed for a
    /// document that was not imported.
    ImportReport,
    /// What the document says about itself (`office:meta`) — title, author, dates — read-only;
    /// `grind meta` sets it.
    Properties,
    /// File ▸ Preferences…: the person's settings for every document (`doc/settings.md`).
    Preferences,
    /// The user guide, read-only, in place of the document.
    UserGuide,
    /// The key list: every accelerator this shell answers, read off [`MENUS`]' own labels.
    Shortcuts,
    About,
    /// Every third-party component and its licence (`doc/third-party.md`), in a read-only
    /// popup over `grind_core::third_party`.
    Licences,
}

impl Command {
    /// Every command, in the order that decides their `WM_COMMAND` ids. One added here alone fails
    /// twice: the test below finds it in no menu, and `win.rs`'s match finds no handler.
    pub const ALL: &'static [Command] = &[
        Command::NewSheet,
        Command::NewText,
        Command::NewFromBudget,
        Command::NewFromExpenses,
        Command::NewFromLetter,
        Command::NewFromMeeting,
        Command::Welcome,
        Command::Open,
        Command::Save,
        Command::SaveAs,
        Command::Exit,
        Command::Undo,
        Command::Redo,
        Command::Cut,
        Command::Copy,
        Command::Paste,
        Command::ClearCells,
        Command::FillDown,
        Command::FillRight,
        Command::FillAcross,
        Command::MergeCells,
        Command::UnmergeCells,
        Command::InsertRows,
        Command::InsertRowsBelow,
        Command::DeleteRows,
        Command::InsertCols,
        Command::InsertColsRight,
        Command::DeleteCols,
        Command::InsertChart,
        Command::PreviewChart,
        Command::DeleteChart,
        Command::InsertBarChart,
        Command::InsertLineChart,
        Command::InsertPieChart,
        Command::InsertAreaChart,
        Command::ChartToBar,
        Command::ChartToLine,
        Command::ChartToPie,
        Command::ChartToArea,
        Command::RestyleChart,
        Command::MoveChart,
        Command::ExportChart,
        Command::WrapText,
        Command::BordersAll,
        Command::BordersNone,
        Command::CopyValue,
        Command::CopyFormatting,
        Command::PasteFormatting,
        Command::FormulaToValue,
        Command::HideRows,
        Command::ShowRows,
        Command::HideColumns,
        Command::ShowColumns,
        Command::RowHeight,
        Command::FitColumns,
        Command::FitRows,
        Command::FitSheet,
        Command::FitOnOpen,
        Command::KeepFit,
        Command::ColumnWidth,
        Command::Comment,
        Command::ChooseEntry,
        Command::InsertToday,
        Command::PickDate,
        Command::AcceptEntries,
        Command::DataBars,
        Command::LinkCell,
        Command::FollowLink,
        Command::DefineName,
        Command::RenameName,
        Command::InlineName,
        Command::DeleteName,
        Command::DocumentLocale,
        Command::NormalizeLocale,
        Command::FindCalculation,
        Command::TraceDependencies,
        Command::ScratchCalculator,
        Command::Evaluate,
        Command::GoTo,
        Command::Find,
        Command::FindNext,
        Command::FindPrevious,
        Command::Replace,
        Command::ImportCsv,
        Command::ImportCsvWith,
        Command::ExportCsv,
        Command::ImportMarkdown,
        Command::ExportMarkdown,
        Command::ExportPdf,
        Command::PrintPreview,
        Command::Print,
        Command::PageSetup,
        Command::Recalculate,
        Command::FunctionList,
        Command::ExplainFormula,
        Command::ToggleFriendly,
        Command::ToggleFilter,
        Command::SortAscending,
        Command::SortDescending,
        Command::CopyTotal,
        Command::InsertSum,
        Command::InsertCount,
        Command::InsertAverage,
        Command::PasteTransposed,
        Command::PasteAdd,
        Command::PasteSubtract,
        Command::PasteMultiply,
        Command::PasteDivide,
        Command::FormatTable,
        Command::FormatTableTotals,
        Command::AddRule,
        Command::RemoveRule,
        Command::CurrencyEuro,
        Command::CurrencyDollar,
        Command::CurrencyPound,
        Command::CurrencyMore,
        Command::GroupThousands,
        Command::AlignLeft,
        Command::AlignCenter,
        Command::AlignRight,
        Command::IndentLess,
        Command::IndentMore,
        Command::TextRotation,
        Command::PickBackground,
        Command::NumberFormat,
        Command::FewerDecimals,
        Command::MoreDecimals,
        Command::SheetAdd,
        Command::SheetRename,
        Command::SheetDelete,
        Command::SheetHide,
        Command::SheetShow,
        Command::Freeze,
        Command::PrintRange,
        Command::PrintRepeat,
        Command::DetailsPane,
        Command::SheetNext,
        Command::SheetPrevious,
        Command::Bold,
        Command::Italic,
        Command::Underline,
        Command::Strike,
        Command::Code,
        Command::PickFamily,
        Command::PickSize,
        Command::PickColor,
        Command::PickHighlight,
        Command::ClearFormatting,
        Command::Title,
        Command::Subtitle,
        Command::Paragraph,
        Command::Heading1,
        Command::Heading2,
        Command::Heading3,
        Command::BulletedList,
        Command::NumberedList,
        Command::Outline,
        Command::BlockKindDialog,
        Command::InsertPicture,
        Command::AltText,
        Command::ReplacePicture,
        Command::InsertTable,
        Command::RepeatHeaderRow,
        Command::EqualColumns,
        Command::Bookmark,
        Command::InsertFootnote,
        Command::InsertEndnote,
        Command::EditNote,
        Command::Link,
        Command::RemoveLink,
        Command::ParagraphStyle,
        Command::ParagraphUp,
        Command::ParagraphDown,
        Command::ParagraphDelete,
        Command::FocusMode,
        Command::ShowSource,
        Command::CheckDocument,
        Command::NextMisspelling,
        Command::Languages,
        Command::PersonalDictionary,
        Command::ToggleSpelling,
        Command::NextGrammarFinding,
        Command::ToggleGrammar,
        Command::GrammarStyle,
        Command::ToggleRoles,
        Command::ToggleFindings,
        Command::ToggleFormulas,
        Command::ZoomIn,
        Command::ZoomOut,
        Command::ZoomReset,
        Command::ToggleNames,
        Command::ImportReport,
        Command::Properties,
        Command::Preferences,
        Command::UserGuide,
        Command::Shortcuts,
        Command::About,
        Command::Licences,
    ];

    /// The `WM_COMMAND` id this verb arrives as, offset by 100 so a control notification's id
    /// (name box 1, editor 2) cannot collide with a menu command's: Win32 sends both in one
    /// message, told apart by the high word, and this makes a mistake visible.
    pub fn id(self) -> u16 {
        let at = Self::ALL
            .iter()
            .position(|c| *c == self)
            .expect("every command is in ALL");
        FIRST_ID + at as u16
    }

    /// The starter verbs, in `grind_open::STARTERS`' order.
    pub const STARTERS: [Command; 4] = [
        Command::NewFromBudget,
        Command::NewFromExpenses,
        Command::NewFromLetter,
        Command::NewFromMeeting,
    ];

    /// Which of `grind_open::STARTERS` this verb starts from, by index — `None` for every other.
    pub fn starter(self) -> Option<usize> {
        Self::STARTERS.iter().position(|c| *c == self)
    }

    /// The three currency verbs, `numfmt::CURRENCIES`' first.
    pub const CURRENCIES: [Command; 3] = [
        Command::CurrencyEuro,
        Command::CurrencyDollar,
        Command::CurrencyPound,
    ];

    /// The *Insert … Chart* verbs and the *Change to …* ones, each in
    /// `ChartKind::ALL`'s order.
    pub const INSERT_CHART_KINDS: [Command; 4] = [
        Command::InsertBarChart,
        Command::InsertLineChart,
        Command::InsertPieChart,
        Command::InsertAreaChart,
    ];
    pub const CHART_KINDS: [Command; 4] = [
        Command::ChartToBar,
        Command::ChartToLine,
        Command::ChartToPie,
        Command::ChartToArea,
    ];

    /// The kind an *Insert … Chart* verb inserts, or `None` for every other verb.
    pub fn inserts_chart_kind(self) -> Option<grind_sheet::ChartKind> {
        Self::INSERT_CHART_KINDS
            .iter()
            .position(|c| *c == self)
            .map(|i| grind_sheet::ChartKind::ALL[i])
    }

    /// The kind a *Change to …* verb turns a chart into, or `None` for every other verb.
    pub fn chart_kind(self) -> Option<grind_sheet::ChartKind> {
        Self::CHART_KINDS
            .iter()
            .position(|c| *c == self)
            .map(|i| grind_sheet::ChartKind::ALL[i])
    }

    /// Whether the verb is about paper, which a Markdown document has none of.
    pub fn for_paper(self) -> bool {
        matches!(self, Command::PageSetup | Command::PrintPreview)
    }

    /// Which of `numfmt::CURRENCIES` this verb writes, by index — `None` for every other verb.
    pub fn currency(self) -> Option<usize> {
        Self::CURRENCIES.iter().position(|c| *c == self)
    }

    /// Whether a separator goes before it where a context menu lists it after `before`: the
    /// inserts and deletes are a group, hiding and sizing one, the currencies one.
    pub fn starts_group(self, before: Option<Command>) -> bool {
        let group = |command: Command| match command {
            Command::InsertRows
            | Command::InsertRowsBelow
            | Command::DeleteRows
            | Command::InsertCols
            | Command::InsertColsRight
            | Command::DeleteCols => 1,
            Command::HideRows
            | Command::ShowRows
            | Command::RowHeight
            | Command::FitRows
            | Command::HideColumns
            | Command::ShowColumns
            | Command::ColumnWidth
            | Command::FitColumns => 2,
            _ if command.currency().is_some() || command == Command::CurrencyMore => 3,
            _ => 0,
        };
        before.is_some_and(|before| group(before) != group(self))
    }
}

/// The first id a menu command may take. Below it are the child controls' ids.
pub const FIRST_ID: u16 = 100;

/// The first id of a spelling popup's rows — a misspelt word's suggestions, then Ignore All and
/// Add to Dictionary ([`SPELLING_IDS`] in all). Not commands, since they depend on the word under
/// the pointer: numbered per popup, clear of every [`Command::id`], and returned by
/// `TrackPopupMenuEx` rather than posted.
pub const SPELLING_FIRST_ID: u16 = 0x7000;
pub const SPELLING_IDS: u16 = 10;

/// The first id of a grammar popup's rows — a finding's replacements, then Ignore Rule
/// ([`GRAMMAR_IDS`] in all) — numbered the way spelling's are, after them.
pub const GRAMMAR_FIRST_ID: u16 = 0x7100;
pub const GRAMMAR_IDS: u16 = 8;

/// Which command a `WM_COMMAND` id names, or `None` for one that is not a menu command.
pub fn command_for(id: u16) -> Option<Command> {
    id.checked_sub(FIRST_ID)
        .and_then(|at| Command::ALL.get(usize::from(at)))
        .copied()
}

/// One entry in a menu: a verb, or the line between two groups of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// The label carries its own `&` mnemonic, which is what Windows draws underlined, and the
    /// accelerator's *name* after a tab — the convention every Win32 menu follows.
    Verb {
        command: Command,
        label: &'static str,
    },
    Separator,
    /// A submenu, grouping one kind of object's verbs (`doc/inspector.md` §4).
    Sub {
        label: &'static str,
        items: &'static [Item],
    },
}

/// One top-level menu.
#[derive(Clone, Copy, Debug)]
pub struct Menu {
    pub title: &'static str,
    pub items: &'static [Item],
}

/// The menu bar, in the office layout people already know (`doc/inspector.md` §4): Insert for
/// what goes into the document, Format with a submenu per kind of object, Tools for checking.
/// Both panes share it, each seeing its own verbs through `applies_to`, and Format carries every
/// control of either pane's strip too, so each has a key and a keyboard path.
pub const MENUS: &[Menu] = &[
    Menu {
        title: "&File",
        items: &[
            Item::Verb {
                command: Command::NewSheet,
                label: "&New Spreadsheet\tCtrl+N",
            },
            Item::Verb {
                command: Command::NewText,
                label: "New &Text Document\tCtrl+Shift+N",
            },
            Item::Sub {
                label: "New &from Starter",
                items: &[
                    Item::Verb {
                        command: Command::NewFromBudget,
                        label: "Monthly &Budget",
                    },
                    Item::Verb {
                        command: Command::NewFromExpenses,
                        label: "&Shared Expenses",
                    },
                    Item::Verb {
                        command: Command::NewFromLetter,
                        label: "&Letter",
                    },
                    Item::Verb {
                        command: Command::NewFromMeeting,
                        label: "&Meeting Notes",
                    },
                ],
            },
            Item::Verb {
                command: Command::Open,
                label: "&Open…\tCtrl+O",
            },
            Item::Verb {
                command: Command::Welcome,
                label: "&Welcome Screen",
            },
            Item::Verb {
                command: Command::ImportReport,
                label: "Import &Report",
            },
            Item::Verb {
                command: Command::Properties,
                label: "Docu&ment Properties…",
            },
            Item::Separator,
            Item::Verb {
                command: Command::Save,
                label: "&Save\tCtrl+S",
            },
            Item::Verb {
                command: Command::SaveAs,
                label: "Save &As…\tCtrl+Shift+S",
            },
            Item::Separator,
            // The one non-ODF format (`doc/not-doing.md` §2), where Windows puts Import and Export,
            // in its own section since importing is not a way of saving; the text pane's twins are
            // Markdown.
            Item::Verb {
                command: Command::ImportCsv,
                label: "&Import CSV…",
            },
            Item::Verb {
                command: Command::ImportCsvWith,
                label: "Import CSV wit&h Options…",
            },
            Item::Verb {
                command: Command::ExportCsv,
                label: "&Export CSV…",
            },
            Item::Verb {
                command: Command::ImportMarkdown,
                label: "&Import Markdown…",
            },
            Item::Verb {
                command: Command::ExportMarkdown,
                label: "&Export Markdown…",
            },
            Item::Verb {
                command: Command::ExportPdf,
                label: "Export P&DF…",
            },
            Item::Verb {
                command: Command::PrintPreview,
                label: "Print Pre&view\tCtrl+Shift+P",
            },
            Item::Verb {
                command: Command::Print,
                label: "&Print…\tCtrl+P",
            },
            Item::Verb {
                command: Command::PrintRange,
                label: "Print Only the Se&lection",
            },
            Item::Verb {
                command: Command::PrintRepeat,
                label: "Repeat Rows on Every Pa&ge",
            },
            Item::Verb {
                command: Command::PageSetup,
                label: "Page Set&up…",
            },
            Item::Separator,
            Item::Verb {
                command: Command::Preferences,
                label: "Preferen&ces…",
            },
            Item::Separator,
            Item::Verb {
                command: Command::Exit,
                label: "E&xit\tAlt+F4",
            },
        ],
    },
    Menu {
        title: "&Edit",
        items: &[
            Item::Verb {
                command: Command::Undo,
                label: "&Undo\tCtrl+Z",
            },
            Item::Verb {
                command: Command::Redo,
                label: "&Redo\tCtrl+Y",
            },
            Item::Separator,
            Item::Verb {
                command: Command::Cut,
                label: "Cu&t\tCtrl+X",
            },
            Item::Verb {
                command: Command::Copy,
                label: "&Copy\tCtrl+C",
            },
            Item::Verb {
                command: Command::Paste,
                label: "&Paste\tCtrl+V",
            },
            Item::Sub {
                label: "Paste Specia&l",
                items: &[
                    Item::Verb {
                        command: Command::PasteTransposed,
                        label: "&Transposed",
                    },
                    Item::Verb {
                        command: Command::PasteAdd,
                        label: "&Add",
                    },
                    Item::Verb {
                        command: Command::PasteSubtract,
                        label: "&Subtract",
                    },
                    Item::Verb {
                        command: Command::PasteMultiply,
                        label: "&Multiply",
                    },
                    Item::Verb {
                        command: Command::PasteDivide,
                        label: "&Divide",
                    },
                ],
            },
            Item::Verb {
                command: Command::ClearCells,
                label: "&Delete\tDel",
            },
            Item::Separator,
            Item::Verb {
                command: Command::FillDown,
                label: "Fill Do&wn\tCtrl+D",
            },
            Item::Verb {
                command: Command::FillRight,
                label: "Fill Rig&ht\tCtrl+R",
            },
            Item::Verb {
                command: Command::FillAcross,
                label: "Fill Acro&ss",
            },
            Item::Separator,
            Item::Verb {
                command: Command::CopyValue,
                label: "Cop&y Value",
            },
            Item::Verb {
                command: Command::FormulaToValue,
                label: "For&mula to Value",
            },
            Item::Verb {
                command: Command::CopyFormatting,
                label: "Copy Formatt&ing",
            },
            Item::Verb {
                command: Command::PasteFormatting,
                label: "P&aste Formatting",
            },
            Item::Separator,
            Item::Verb {
                command: Command::Find,
                label: "&Find…\tCtrl+F",
            },
            Item::Verb {
                command: Command::FindNext,
                label: "Find &Next\tF3",
            },
            Item::Verb {
                command: Command::FindPrevious,
                label: "Find Pre&vious\tShift+F3",
            },
            Item::Verb {
                command: Command::Replace,
                label: "R&eplace…\tCtrl+H",
            },
            Item::Separator,
            Item::Verb {
                command: Command::GoTo,
                label: "&Go To…\tF5",
            },
            Item::Verb {
                command: Command::Outline,
                label: "&Outline…\tCtrl+Shift+O",
            },
            Item::Separator,
            Item::Verb {
                command: Command::ParagraphUp,
                label: "Move Paragrap&h Up",
            },
            Item::Verb {
                command: Command::ParagraphDown,
                label: "Move Paragraph Do&wn",
            },
            Item::Verb {
                command: Command::ParagraphDelete,
                label: "Delete Paragr&aph",
            },
        ],
    },
    Menu {
        title: "&View",
        items: &[
            Item::Verb {
                command: Command::ZoomIn,
                label: "Zoom &In\tCtrl+=",
            },
            Item::Verb {
                command: Command::ZoomOut,
                label: "Zoom O&ut\tCtrl+-",
            },
            Item::Verb {
                command: Command::ZoomReset,
                label: "Reset &Zoom",
            },
            Item::Separator,
            Item::Verb {
                command: Command::DetailsPane,
                label: "&Details Pane\tAlt+Shift+P",
            },
            Item::Separator,
            Item::Verb {
                command: Command::ToggleFormulas,
                label: "Show Fo&rmulas",
            },
            Item::Verb {
                command: Command::ToggleFriendly,
                label: "&Friendly Formulas",
            },
            Item::Separator,
            Item::Verb {
                command: Command::ToggleRoles,
                label: "Cell R&oles",
            },
            Item::Verb {
                command: Command::ToggleFindings,
                label: "M&ark Cells with Findings\tShift+F8",
            },
            Item::Verb {
                command: Command::ToggleNames,
                label: "&Names",
            },
            Item::Separator,
            Item::Verb {
                command: Command::Freeze,
                label: "Freeze Rows and &Columns",
            },
            Item::Separator,
            Item::Verb {
                command: Command::FocusMode,
                label: "F&ocus Mode\tF11",
            },
            Item::Verb {
                command: Command::ShowSource,
                label: "Show &Source\tCtrl+Shift+U",
            },
            Item::Separator,
            Item::Verb {
                command: Command::FitOnOpen,
                label: "Fi&t on Open",
            },
            Item::Verb {
                command: Command::KeepFit,
                label: "&Keep These Sizes",
            },
        ],
    },
    Menu {
        title: "&Insert",
        items: &[
            Item::Verb {
                command: Command::InsertRows,
                label: "Insert Rows &Above\tAlt+Shift+Up",
            },
            Item::Verb {
                command: Command::InsertRowsBelow,
                label: "Insert Rows Belo&w\tAlt+Shift+Down",
            },
            Item::Verb {
                command: Command::InsertCols,
                label: "Insert Colu&mns Left\tAlt+Shift+Left",
            },
            Item::Verb {
                command: Command::InsertColsRight,
                label: "Insert Col&umns Right\tAlt+Shift+Right",
            },
            Item::Separator,
            Item::Sub {
                label: "&Chart",
                items: &[
                    Item::Verb {
                        command: Command::InsertChart,
                        label: "&Suggested Chart",
                    },
                    Item::Verb {
                        command: Command::InsertBarChart,
                        label: "&Bar Chart",
                    },
                    Item::Verb {
                        command: Command::InsertLineChart,
                        label: "&Line Chart",
                    },
                    Item::Verb {
                        command: Command::InsertPieChart,
                        label: "&Pie Chart",
                    },
                    Item::Verb {
                        command: Command::InsertAreaChart,
                        label: "&Area Chart",
                    },
                    Item::Separator,
                    Item::Verb {
                        command: Command::PreviewChart,
                        label: "Chart Pre&view…",
                    },
                ],
            },
            Item::Verb {
                command: Command::FunctionList,
                label: "&Function…\tCtrl+Shift+F",
            },
            Item::Verb {
                command: Command::InsertPicture,
                label: "&Picture…\tCtrl+Shift+I",
            },
            Item::Verb {
                command: Command::InsertTable,
                label: "&Table…\tCtrl+Shift+T",
            },
            Item::Verb {
                command: Command::Bookmark,
                label: "&Bookmark Here…\tCtrl+Shift+F5",
            },
            Item::Verb {
                command: Command::InsertFootnote,
                label: "Foot&note…",
            },
            Item::Verb {
                command: Command::InsertEndnote,
                label: "&Endnote…",
            },
            Item::Verb {
                command: Command::EditNote,
                label: "Edit N&ote…",
            },
            Item::Verb {
                command: Command::Link,
                label: "&Link…\tCtrl+K",
            },
            Item::Verb {
                command: Command::RemoveLink,
                label: "&Remove Link",
            },
        ],
    },
    Menu {
        title: "F&ormat",
        items: &[
            Item::Verb {
                command: Command::Bold,
                label: "&Bold\tCtrl+B",
            },
            Item::Verb {
                command: Command::Italic,
                label: "&Italic\tCtrl+I",
            },
            Item::Verb {
                command: Command::Underline,
                label: "&Underline\tCtrl+U",
            },
            Item::Verb {
                command: Command::Strike,
                label: "&Strikethrough\tCtrl+Shift+X",
            },
            Item::Verb {
                command: Command::Code,
                label: "&Monospace\tCtrl+Shift+M",
            },
            Item::Separator,
            Item::Verb {
                command: Command::PickFamily,
                label: "&Font…",
            },
            Item::Verb {
                command: Command::PickSize,
                label: "Si&ze…",
            },
            Item::Verb {
                command: Command::PickColor,
                label: "Text &Colour…",
            },
            Item::Verb {
                command: Command::PickHighlight,
                label: "&Highlight…",
            },
            Item::Separator,
            Item::Sub {
                label: "Ali&gnment",
                items: &[
                    Item::Verb {
                        command: Command::AlignLeft,
                        label: "Align &Left",
                    },
                    Item::Verb {
                        command: Command::AlignCenter,
                        label: "&Center",
                    },
                    Item::Verb {
                        command: Command::AlignRight,
                        label: "Align &Right",
                    },
                    Item::Separator,
                    Item::Verb {
                        command: Command::IndentLess,
                        label: "&Decrease Indent",
                    },
                    Item::Verb {
                        command: Command::IndentMore,
                        label: "&Increase Indent",
                    },
                    Item::Separator,
                    Item::Verb {
                        command: Command::TextRotation,
                        label: "&Text Rotation…",
                    },
                    Item::Verb {
                        command: Command::WrapText,
                        label: "&Wrap Text",
                    },
                ],
            },
            Item::Sub {
                label: "&Number",
                items: &[
                    Item::Verb {
                        command: Command::NumberFormat,
                        label: "Number &Format…",
                    },
                    Item::Separator,
                    Item::Verb {
                        command: Command::FewerDecimals,
                        label: "&Decrease Decimals",
                    },
                    Item::Verb {
                        command: Command::MoreDecimals,
                        label: "&Increase Decimals",
                    },
                    Item::Verb {
                        command: Command::GroupThousands,
                        label: "Use &1000 Separator",
                    },
                    Item::Separator,
                    Item::Verb {
                        command: Command::CurrencyEuro,
                        label: "Currency: Eu&ro (€)",
                    },
                    Item::Verb {
                        command: Command::CurrencyDollar,
                        label: "Currency: US Doll&ar ($)",
                    },
                    Item::Verb {
                        command: Command::CurrencyPound,
                        label: "Currency: &Pound Sterling (£)",
                    },
                    Item::Verb {
                        command: Command::CurrencyMore,
                        label: "&More Currencies…",
                    },
                ],
            },
            Item::Sub {
                label: "C&ells",
                items: &[
                    Item::Verb {
                        command: Command::PickBackground,
                        label: "Cell &Background…",
                    },
                    Item::Verb {
                        command: Command::BordersAll,
                        label: "&All Borders",
                    },
                    Item::Verb {
                        command: Command::BordersNone,
                        label: "&Remove Borders",
                    },
                    Item::Separator,
                    Item::Verb {
                        command: Command::MergeCells,
                        label: "&Merge Cells",
                    },
                    Item::Verb {
                        command: Command::UnmergeCells,
                        label: "&Unmerge Cells",
                    },
                ],
            },
            Item::Sub {
                label: "Ro&ws and Columns",
                items: &[
                    Item::Verb {
                        command: Command::DeleteRows,
                        label: "D&elete Rows",
                    },
                    Item::Verb {
                        command: Command::DeleteCols,
                        label: "Dele&te Columns",
                    },
                    Item::Separator,
                    Item::Verb {
                        command: Command::RowHeight,
                        label: "Row &Height…",
                    },
                    Item::Verb {
                        command: Command::ColumnWidth,
                        label: "Column &Width…",
                    },
                    Item::Verb {
                        command: Command::FitRows,
                        label: "Fit &Row Height",
                    },
                    Item::Verb {
                        command: Command::FitColumns,
                        label: "&Fit Column Width",
                    },
                    Item::Separator,
                    Item::Verb {
                        command: Command::HideRows,
                        label: "H&ide Rows",
                    },
                    Item::Verb {
                        command: Command::ShowRows,
                        label: "&Show Rows",
                    },
                    Item::Verb {
                        command: Command::HideColumns,
                        label: "Hi&de Columns",
                    },
                    Item::Verb {
                        command: Command::ShowColumns,
                        label: "Sh&ow Columns",
                    },
                ],
            },
            Item::Sub {
                label: "&Paragraph Style",
                items: &[
                    Item::Verb {
                        command: Command::Title,
                        label: "&Title",
                    },
                    Item::Verb {
                        command: Command::Subtitle,
                        label: "&Subtitle",
                    },
                    Item::Verb {
                        command: Command::Paragraph,
                        label: "&Paragraph\tCtrl+0",
                    },
                    Item::Verb {
                        command: Command::Heading1,
                        label: "Heading &1\tCtrl+1",
                    },
                    Item::Verb {
                        command: Command::Heading2,
                        label: "Heading &2\tCtrl+2",
                    },
                    Item::Verb {
                        command: Command::Heading3,
                        label: "Heading &3\tCtrl+3",
                    },
                    Item::Separator,
                    Item::Verb {
                        command: Command::BulletedList,
                        label: "&Bulleted List",
                    },
                    Item::Verb {
                        command: Command::NumberedList,
                        label: "Nu&mbered List",
                    },
                    Item::Separator,
                    Item::Verb {
                        command: Command::BlockKindDialog,
                        label: "Block &Kind…\tCtrl+Shift+K",
                    },
                    Item::Verb {
                        command: Command::ParagraphStyle,
                        label: "Style &Name…",
                    },
                ],
            },
            Item::Verb {
                command: Command::AltText,
                label: "Picture &Alt Text…",
            },
            Item::Verb {
                command: Command::ReplacePicture,
                label: "&Replace Picture…",
            },
            Item::Verb {
                command: Command::RepeatHeaderRow,
                label: "Repea&t Header Row",
            },
            Item::Verb {
                command: Command::EqualColumns,
                label: "E&qual Column Widths",
            },
            Item::Separator,
            Item::Verb {
                command: Command::AddRule,
                label: "Add Con&ditional Format…",
            },
            Item::Verb {
                command: Command::RemoveRule,
                label: "Re&move Conditional Format…",
            },
            Item::Verb {
                command: Command::DataBars,
                label: "Dat&a Bars…",
            },
            Item::Separator,
            Item::Verb {
                command: Command::FormatTable,
                label: "Format as &Table",
            },
            Item::Verb {
                command: Command::FormatTableTotals,
                label: "Format as Table with T&otals…",
            },
            Item::Separator,
            Item::Sub {
                label: "C&hart",
                items: &[
                    Item::Verb {
                        command: Command::ChartToBar,
                        label: "Change to &Bar Chart",
                    },
                    Item::Verb {
                        command: Command::ChartToLine,
                        label: "Change to &Line Chart",
                    },
                    Item::Verb {
                        command: Command::ChartToPie,
                        label: "Change to &Pie Chart",
                    },
                    Item::Verb {
                        command: Command::ChartToArea,
                        label: "Change to &Area Chart",
                    },
                    Item::Verb {
                        command: Command::RestyleChart,
                        label: "Change &Chart…",
                    },
                    Item::Separator,
                    Item::Verb {
                        command: Command::MoveChart,
                        label: "Move Chart &Here",
                    },
                    Item::Verb {
                        command: Command::ExportChart,
                        label: "E&xport Chart…",
                    },
                    Item::Verb {
                        command: Command::DeleteChart,
                        label: "&Delete Chart",
                    },
                ],
            },
            Item::Separator,
            Item::Verb {
                command: Command::ClearFormatting,
                label: "C&lear Formatting",
            },
        ],
    },
    Menu {
        title: "&Sheet",
        items: &[
            Item::Verb {
                command: Command::SheetAdd,
                label: "&Add…",
            },
            Item::Verb {
                command: Command::SheetRename,
                label: "&Rename…",
            },
            Item::Verb {
                command: Command::SheetDelete,
                label: "&Delete",
            },
            Item::Verb {
                command: Command::SheetHide,
                label: "Hide Sheet Awa&y",
            },
            Item::Verb {
                command: Command::SheetShow,
                label: "Bring Bac&k a Hidden Sheet…",
            },
            Item::Separator,
            Item::Verb {
                command: Command::SheetNext,
                label: "Ne&xt\tCtrl+PgDn",
            },
            Item::Verb {
                command: Command::SheetPrevious,
                label: "Pre&vious\tCtrl+PgUp",
            },
            Item::Separator,
            Item::Verb {
                command: Command::Comment,
                label: "&Comment on This Cell…",
            },
            Item::Verb {
                command: Command::ChooseEntry,
                label: "Choose from Li&st\tAlt+Down",
            },
            Item::Verb {
                command: Command::InsertToday,
                label: "Insert &Today's Date\tCtrl+;",
            },
            Item::Verb {
                command: Command::PickDate,
                label: "&Pick a Date…",
            },
            Item::Verb {
                command: Command::AcceptEntries,
                label: "Accepted &Entries…",
            },
            Item::Verb {
                command: Command::LinkCell,
                label: "L&ink This Cell…",
            },
            Item::Verb {
                command: Command::FollowLink,
                label: "&Open Link",
            },
            Item::Sub {
                label: "Na&mes",
                items: &[
                    Item::Verb {
                        command: Command::DefineName,
                        label: "&Define for the Selection…",
                    },
                    Item::Verb {
                        command: Command::RenameName,
                        label: "&Rename…",
                    },
                    Item::Verb {
                        command: Command::InlineName,
                        label: "&Inline into Formulas…",
                    },
                    Item::Verb {
                        command: Command::DeleteName,
                        label: "De&lete…",
                    },
                ],
            },
            Item::Separator,
            Item::Verb {
                command: Command::FitSheet,
                label: "Fit Content to Ce&lls",
            },
        ],
    },
    Menu {
        title: "&Data",
        items: &[
            Item::Verb {
                command: Command::Recalculate,
                label: "&Recalculate\tF9",
            },
            Item::Separator,
            Item::Verb {
                command: Command::SortAscending,
                label: "Sort &Ascending",
            },
            Item::Verb {
                command: Command::SortDescending,
                label: "Sort &Descending",
            },
            Item::Verb {
                command: Command::CopyTotal,
                label: "Copy the Selection's &Total",
            },
            Item::Verb {
                command: Command::InsertSum,
                label: "Insert Sum &Below",
            },
            Item::Verb {
                command: Command::InsertCount,
                label: "Insert C&ount Below",
            },
            Item::Verb {
                command: Command::InsertAverage,
                label: "Insert Average Belo&w",
            },
            Item::Verb {
                command: Command::ToggleFilter,
                label: "Auto&filter\tCtrl+Shift+L",
            },
            Item::Separator,
            Item::Verb {
                command: Command::ExplainFormula,
                label: "&Explain Formula…\tCtrl+Shift+E",
            },
            Item::Verb {
                command: Command::Evaluate,
                label: "E&valuate…",
            },
            Item::Verb {
                command: Command::FindCalculation,
                label: "Find a Calc&ulation…",
            },
            Item::Verb {
                command: Command::TraceDependencies,
                label: "Tra&ce Dependencies…",
            },
            Item::Separator,
            Item::Verb {
                command: Command::DocumentLocale,
                label: "Docu&ment Locale…",
            },
            Item::Verb {
                command: Command::NormalizeLocale,
                label: "&Normalize Number Locale",
            },
        ],
    },
    Menu {
        title: "&Tools",
        items: &[
            Item::Verb {
                command: Command::CheckDocument,
                label: "&Check Document\tF8",
            },
            Item::Separator,
            Item::Verb {
                command: Command::ToggleSpelling,
                label: "Check S&pelling\tShift+F7",
            },
            Item::Verb {
                command: Command::NextMisspelling,
                label: "Next &Misspelling\tF7",
            },
            Item::Verb {
                command: Command::Languages,
                label: "&Languages…",
            },
            Item::Verb {
                command: Command::PersonalDictionary,
                label: "Personal &Dictionary…",
            },
            Item::Separator,
            Item::Verb {
                command: Command::ToggleGrammar,
                label: "Check &Grammar",
            },
            Item::Verb {
                command: Command::NextGrammarFinding,
                label: "Next Grammar &Finding\tCtrl+F7",
            },
            Item::Verb {
                command: Command::GrammarStyle,
                label: "Grammar St&yle Suggestions",
            },
            Item::Separator,
            Item::Verb {
                command: Command::ScratchCalculator,
                label: "&Scratch Calculator…",
            },
        ],
    },
    Menu {
        title: "&Help",
        items: &[
            Item::Verb {
                command: Command::UserGuide,
                label: "&User Guide\tF1",
            },
            Item::Verb {
                command: Command::Shortcuts,
                label: "&Keyboard Shortcuts",
            },
            Item::Verb {
                command: Command::About,
                label: "&About Grind",
            },
            Item::Verb {
                command: Command::Licences,
                label: "Third-Party &Licences",
            },
        ],
    },
];

/// The label a command shows in whichever menu names it — the one copy, so a context menu shows a
/// verb by the bar's spelling, `\t`-separated accelerator included.
pub fn label_for(command: Command) -> Option<&'static str> {
    all_verbs()
        .into_iter()
        .find_map(|(c, label)| (c == command).then_some(label))
}

/// `label` as it is shown, in the person's language. The keyboard's letter in a translated one is the
/// first of a word that no item before it has `taken`, else any other letter of it.
pub fn spoken(label: &str, taken: &mut Vec<char>) -> String {
    let (name, keys) = label.split_once('\t').unwrap_or((label, ""));
    let plain = name.replace('&', "");
    let words = grind_core::said(&plain);
    let letter = crate::menubar::mnemonic(name).filter(|letter| !taken.contains(letter));
    let shown = match letter {
        Some(letter) if words == plain => {
            taken.push(letter);
            name.to_owned()
        }
        _ => with_mnemonic(words, taken),
    };
    match keys {
        "" => shown,
        keys => format!("{shown}\t{}", grind_core::said_keys(keys)),
    }
}

fn with_mnemonic(words: &str, taken: &mut Vec<char>) -> String {
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    let starts = words.char_indices().filter(|(at, _)| {
        words[..*at]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric())
    });
    let letter = (starts.chain(words.char_indices()))
        .find(|(_, c)| c.is_alphanumeric() && !taken.contains(&lower(*c)));
    let Some((at, letter)) = letter else {
        return words.to_owned();
    };
    taken.push(lower(letter));
    format!("{}&{}", &words[..at], &words[at..])
}

/// Every verb in the bar with its label, submenus included, in the order a person meets them.
fn all_verbs() -> Vec<(Command, &'static str)> {
    fn walk(items: &'static [Item], out: &mut Vec<(Command, &'static str)>) {
        for item in items {
            match item {
                Item::Verb { command, label } => out.push((*command, *label)),
                Item::Separator => {}
                Item::Sub { items, .. } => walk(items, out),
            }
        }
    }
    let mut out = Vec::new();
    for menu in MENUS {
        walk(menu.items, &mut out);
    }
    out
}

/// Every command with a `\t`-separated accelerator, a line each — name, tab, key, which
/// `dialog::show_list` draws as two columns: a read of the labels every item already has, so the
/// list and the bar cannot disagree. In [`MENUS`]' order, the one a person meets them in, with the
/// mnemonic's `&` stripped.
pub fn shortcuts() -> Vec<String> {
    all_verbs()
        .into_iter()
        .filter_map(|(_, label)| label.split_once('\t'))
        .map(|(name, key)| {
            let name = name.replace('&', "");
            format!(
                "{}\t{}",
                grind_core::said(&name),
                grind_core::said_keys(key)
            )
        })
        .collect()
}

/// Which verb a keystroke asks for, if any — consulted **before** the navigation keymap, so Ctrl+S
/// is Save though `S` can be typed into a cell, and Ctrl+PageDown is "next sheet" though `PageDown`
/// is a motion. Silent about Delete: clearing is a verb, but the key means it only in Ready mode,
/// which is `sheet/state.rs`'s to decide.
pub fn accelerator(key: Key, mods: Mods) -> Option<Command> {
    if mods.alt {
        return match (key, mods.ctrl, mods.shift) {
            (Key::Char('P'), false, true) => Some(Command::DetailsPane),
            (Key::Up, false, true) => Some(Command::InsertRows),
            (Key::Down, false, true) => Some(Command::InsertRowsBelow),
            (Key::Down, false, false) => Some(Command::ChooseEntry),
            (Key::Left, false, true) => Some(Command::InsertCols),
            (Key::Right, false, true) => Some(Command::InsertColsRight),
            _ => None,
        };
    }
    match (key, mods.ctrl, mods.shift) {
        (Key::Char('N'), true, false) => Some(Command::NewSheet),
        (Key::Char('N'), true, true) => Some(Command::NewText),
        (Key::Char('O'), true, false) => Some(Command::Open),
        (Key::Char('S'), true, false) => Some(Command::Save),
        (Key::Char('S'), true, true) => Some(Command::SaveAs),
        (Key::Char('P'), true, false) => Some(Command::Print),
        (Key::Char('P'), true, true) => Some(Command::PrintPreview),
        (Key::Char('Z'), true, false) => Some(Command::Undo),
        (Key::Char('Y'), true, false) => Some(Command::Redo),
        (Key::Char('X'), true, false) => Some(Command::Cut),
        (Key::Char('C'), true, false) => Some(Command::Copy),
        (Key::Char('V'), true, false) => Some(Command::Paste),
        (Key::PageDown, true, _) => Some(Command::SheetNext),
        (Key::PageUp, true, _) => Some(Command::SheetPrevious),
        (Key::F9, false, false) => Some(Command::Recalculate),
        (Key::Char('='), true, _) => Some(Command::ZoomIn),
        (Key::Char('-'), true, false) => Some(Command::ZoomOut),
        // Where `;` is typed with Shift, as on a German keyboard, Shift is part of the key.
        (Key::Char(';'), true, _) => Some(Command::InsertToday),
        (Key::Char('D'), true, false) => Some(Command::FillDown),
        (Key::Char('R'), true, false) => Some(Command::FillRight),
        (Key::Char('B'), true, false) => Some(Command::Bold),
        (Key::Char('I'), true, false) => Some(Command::Italic),
        (Key::Char('U'), true, false) => Some(Command::Underline),
        (Key::Char('X'), true, true) => Some(Command::Strike),
        (Key::Char('M'), true, true) => Some(Command::Code),
        (Key::Char('0'), true, false) => Some(Command::Paragraph),
        (Key::Char('1'), true, false) => Some(Command::Heading1),
        (Key::Char('2'), true, false) => Some(Command::Heading2),
        (Key::Char('3'), true, false) => Some(Command::Heading3),
        (Key::Char('O'), true, true) => Some(Command::Outline),
        (Key::Char('K'), true, true) => Some(Command::BlockKindDialog),
        (Key::Char('K'), true, false) => Some(Command::Link),
        (Key::Char('I'), true, true) => Some(Command::InsertPicture),
        (Key::Char('T'), true, true) => Some(Command::InsertTable),
        (Key::F5, true, true) => Some(Command::Bookmark),
        (Key::Char('U'), true, true) => Some(Command::ShowSource),
        (Key::Char('F'), true, true) => Some(Command::FunctionList),
        (Key::Char('E'), true, true) => Some(Command::ExplainFormula),
        (Key::Char('L'), true, true) => Some(Command::ToggleFilter),
        (Key::F1, false, false) => Some(Command::UserGuide),
        (Key::F11, false, false) => Some(Command::FocusMode),
        (Key::F8, false, false) => Some(Command::CheckDocument),
        (Key::F8, false, true) => Some(Command::ToggleFindings),
        (Key::F7, false, false) => Some(Command::NextMisspelling),
        (Key::F7, false, true) => Some(Command::ToggleSpelling),
        (Key::F7, true, false) => Some(Command::NextGrammarFinding),
        (Key::Char('F'), true, false) => Some(Command::Find),
        (Key::Char('H'), true, false) => Some(Command::Replace),
        (Key::F3, false, false) => Some(Command::FindNext),
        (Key::F3, false, true) => Some(Command::FindPrevious),
        _ => None,
    }
}

/// What the window is showing, for the one question the menu bar asks of it: a document of some
/// kind, or the welcome screen, which holds none — so the menus never have to guess a kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// The welcome screen — no document, and so only the verbs that make or find one.
    Welcome,
    Document(grind_core::DocumentKind),
    /// A text document without paper.
    Markdown,
}

/// Whether this verb means anything on this surface. [`items_for`] and [`menu_has_items`] are
/// the callers, and `win.rs`'s `build_menu` is theirs.
pub fn applies(command: Command, surface: Surface) -> bool {
    match surface {
        Surface::Welcome => on_welcome(command),
        Surface::Document(kind) => applies_to(command, kind),
        Surface::Markdown => {
            applies_to(command, grind_core::DocumentKind::Text) && !command.for_paper()
        }
    }
}

/// Which verbs mean anything with **no document open** — a short list, since everything else acts
/// on a document. `Command::Welcome` is absent: you are already on it.
fn on_welcome(command: Command) -> bool {
    matches!(
        command,
        Command::NewSheet
            | Command::NewText
            | Command::NewFromBudget
            | Command::NewFromExpenses
            | Command::NewFromLetter
            | Command::NewFromMeeting
            | Command::Open
            | Command::Exit
            | Command::Preferences
            | Command::UserGuide
            | Command::Shortcuts
            | Command::About
            | Command::Licences
    )
}

/// Whether this verb means anything for a document of this kind, answered with no window.
/// `win.rs`'s `build_menu` asks through [`items_for`]/[`menu_has_items`], so `Recalculate` is
/// missing over a text document rather than shown and unclickable. State *within* a kind — Undo
/// with nothing to undo, Paste with an empty clipboard — is a separate question this does not
/// answer, still owed. A command silent about both kinds is a different bug, caught by
/// `Command::ALL` matching `MENUS` below.
///
/// `Presentation` answers `false` to everything: no pane opens for one.
pub fn applies_to(command: Command, kind: grind_core::DocumentKind) -> bool {
    use grind_core::DocumentKind::{Presentation, Spreadsheet, Text};
    match command {
        Command::Recalculate
        | Command::FillDown
        | Command::FillRight
        | Command::CopyValue
        | Command::CopyFormatting
        | Command::PasteFormatting
        | Command::FormulaToValue
        | Command::FillAcross
        | Command::InsertChart
        | Command::PreviewChart
        | Command::DeleteChart
        | Command::InsertBarChart
        | Command::InsertLineChart
        | Command::InsertPieChart
        | Command::InsertAreaChart
        | Command::ChartToBar
        | Command::ChartToLine
        | Command::ChartToPie
        | Command::ChartToArea
        | Command::RestyleChart
        | Command::MoveChart
        | Command::ExportChart
        | Command::WrapText
        | Command::BordersAll
        | Command::BordersNone
        | Command::HideRows
        | Command::ShowRows
        | Command::HideColumns
        | Command::ShowColumns
        | Command::RowHeight
        | Command::FitColumns
        | Command::FitRows
        | Command::FitSheet
        | Command::FitOnOpen
        | Command::KeepFit
        | Command::ColumnWidth
        | Command::Comment
        | Command::ChooseEntry
        | Command::InsertToday
        | Command::PickDate
        | Command::AcceptEntries
        | Command::DataBars
        | Command::LinkCell
        | Command::FollowLink
        | Command::DefineName
        | Command::RenameName
        | Command::InlineName
        | Command::DeleteName
        | Command::DocumentLocale
        | Command::NormalizeLocale
        | Command::FindCalculation
        | Command::TraceDependencies
        | Command::ScratchCalculator
        | Command::Evaluate
        | Command::SheetAdd
        | Command::SheetRename
        | Command::SheetDelete
        | Command::SheetHide
        | Command::SheetShow
        | Command::Freeze
        | Command::PrintRange
        | Command::PrintRepeat
        | Command::SheetNext
        | Command::SheetPrevious
        // The three formula verbs are the grid's for the plainest of reasons: a text document
        // has no formulas, so a function list in one would offer things it cannot hold.
        | Command::FunctionList
        | Command::ExplainFormula
        | Command::ToggleFriendly
        | Command::ToggleFilter
        | Command::SortAscending
        | Command::SortDescending
        | Command::CopyTotal
        | Command::InsertSum
        | Command::InsertCount
        | Command::InsertAverage
        | Command::PasteTransposed
        | Command::PasteAdd
        | Command::PasteSubtract
        | Command::PasteMultiply
        | Command::PasteDivide
        | Command::FormatTable
        | Command::FormatTableTotals
        | Command::AddRule
        | Command::RemoveRule
        | Command::CurrencyEuro
        | Command::CurrencyDollar
        | Command::CurrencyPound
        | Command::CurrencyMore
        | Command::GroupThousands
        // A cell's alignment, fill and number format are `CellStyle` and `numfmt::Format` — the
        // grid's format strip (`sheet/format.rs`); a run of text has none of the three.
        | Command::AlignLeft
        | Command::AlignCenter
        | Command::AlignRight
        | Command::IndentLess
        | Command::IndentMore
        | Command::TextRotation
        | Command::PickBackground
        | Command::NumberFormat
        | Command::FewerDecimals
        | Command::MoreDecimals
        // CSV is cells: fields land in a grid and a range comes out of one, so both are the
        // spreadsheet's even though they sit in the File menu with the universal verbs.
        | Command::ImportCsv
        | Command::ImportCsvWith
        | Command::ExportCsv
        // `doc/view-modes.md`'s role overlay is `CellRole`, the grid's own vocabulary; the text
        // pane has no per-character role.
        | Command::ToggleFormulas
        | Command::ToggleFindings
        | Command::ToggleRoles => matches!(kind, Spreadsheet),
        // The grid's cells and the document's pages both zoom, and both have a Details pane.
        Command::ZoomIn | Command::ZoomOut | Command::ZoomReset | Command::DetailsPane => {
            matches!(kind, Spreadsheet | Text)
        }
        // Bold, italic, a text colour and Clear mean the same thing to a run and to a cell, and
        // each pane answers them over its own style — `CharStyle` there, `CellStyle` here — so they
        // are both panes' verbs, and Ctrl+B is bold wherever the window is.
        Command::Bold
        | Command::Italic
        | Command::Underline
        | Command::Strike
        | Command::PickColor
        | Command::ClearFormatting => matches!(kind, Spreadsheet | Text),
        // Find and replace reach both: `App::find` over cells on the grid, `grind_text::find`
        // over the document's text on the page.
        Command::Find | Command::FindNext | Command::FindPrevious | Command::Replace => {
            matches!(kind, Spreadsheet | Text)
        }
        Command::Code
        | Command::PickFamily
        | Command::PickSize
        | Command::PickHighlight
        | Command::Title
        | Command::Subtitle
        | Command::Paragraph
        | Command::Heading1
        | Command::Heading2
        | Command::Heading3
        | Command::BulletedList
        | Command::NumberedList
        | Command::Outline
        | Command::FocusMode
        | Command::BlockKindDialog
        | Command::InsertPicture
        | Command::AltText
        | Command::ReplacePicture
        | Command::InsertTable
        | Command::RepeatHeaderRow
        | Command::EqualColumns
        | Command::Bookmark
        | Command::InsertFootnote
        | Command::InsertEndnote
        | Command::EditNote
        | Command::Link
        | Command::RemoveLink
        | Command::ParagraphStyle
        | Command::ParagraphUp
        | Command::ParagraphDown
        | Command::ParagraphDelete
        // Markdown is blocks: they land between a document's paragraphs and come out of them.
        | Command::ImportMarkdown
        | Command::ExportMarkdown
        | Command::PageSetup
        // Grammar is for documents, never a spreadsheet's labels (`doc/grammar.md` §1).
        | Command::NextGrammarFinding
        | Command::ToggleGrammar
        | Command::GrammarStyle => matches!(kind, Text),
        // A document's tables merge their cells, and gain and lose rows and columns, as a sheet does.
        // Spelling checks a paragraph's words and a text cell's alike (`doc/spelling.md`).
        // Both go on paper.
        Command::MergeCells
        | Command::UnmergeCells
        | Command::ExportPdf
        | Command::PrintPreview
        | Command::Print
        | Command::InsertRows
        | Command::InsertRowsBelow
        | Command::DeleteRows
        | Command::InsertCols
        | Command::InsertColsRight
        | Command::DeleteCols
        | Command::NextMisspelling
        | Command::PersonalDictionary
        | Command::ToggleSpelling => {
            matches!(kind, Text | Spreadsheet)
        }
        // The two New verbs and the way back to the welcome screen mean the same thing over either
        // document: they replace what the window is showing, and what it is showing now does not
        // change what they do.
        Command::NewSheet
        | Command::NewText
        | Command::NewFromBudget
        | Command::NewFromExpenses
        | Command::NewFromLetter
        | Command::NewFromMeeting
        | Command::Welcome
        | Command::Open
        | Command::Save
        | Command::SaveAs
        | Command::Exit
        | Command::Undo
        | Command::Redo
        | Command::Cut
        | Command::Copy
        | Command::Paste
        | Command::ClearCells
        | Command::GoTo
        // `App::project` and `App::lint` reach either kind, so those two follow the universal
        // group, as does the name overlay, a bookmark being the text pane's name anchor.
        | Command::ShowSource
        | Command::CheckDocument
        | Command::ToggleNames
        | Command::ImportReport
        | Command::Properties
        | Command::Preferences
        | Command::Languages
        | Command::UserGuide
        | Command::Shortcuts
        | Command::About
        | Command::Licences => !matches!(kind, Presentation),
    }
}

/// One menu's items for this surface: a verb with no answer is **omitted**, not greyed, and a
/// separator left with nothing either side goes too. Greying left the sheet's many verbs visible
/// and dead over a text document, which looked like a text pane that still thought it was a grid.
/// A menu can end up empty — [`menu_has_items`] is asked before it goes in the bar — and over the
/// welcome screen only File and Help remain.
pub fn items_for(menu: &Menu, surface: Surface) -> Vec<Item> {
    shown(menu.items, surface)
}

/// [`items_for`] over any list, a submenu's included: a submenu with nothing to show goes too.
pub fn shown(list: &'static [Item], surface: Surface) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::with_capacity(list.len());
    for item in list {
        match item {
            Item::Verb { command, .. } if !applies(*command, surface) => {}
            Item::Sub { items: sub, .. } if shown(sub, surface).is_empty() => {}
            Item::Separator if matches!(items.last(), None | Some(Item::Separator)) => {}
            other => items.push(*other),
        }
    }
    if matches!(items.last(), Some(Item::Separator)) {
        items.pop();
    }
    items
}

/// The verb a script's `menu` names on this surface, by the titles from the bar down as they read
/// in English, with neither the underlined letter's mark nor the key.
pub fn find(path: &[String], surface: Surface) -> Result<Command, String> {
    let reads = |label: &str, title: &str| {
        label.split('\t').next().unwrap_or(label).replace('&', "") == title
    };
    let missing = |title: &str| format!("no menu item {title}");
    let (first, rest) = path.split_first().ok_or_else(|| missing(""))?;
    let menu = (MENUS.iter())
        .find(|menu| reads(menu.title, first))
        .ok_or_else(|| missing(first))?;
    let mut items = items_for(menu, surface);
    for title in rest {
        let found = items.into_iter().find(|item| match item {
            Item::Verb { label, .. } | Item::Sub { label, .. } => reads(label, title),
            Item::Separator => false,
        });
        match found {
            Some(Item::Verb { command, .. }) => return Ok(command),
            Some(Item::Sub { items: sub, .. }) => items = shown(sub, surface),
            _ => return Err(missing(title)),
        }
    }
    Err(format!("{} is a menu", path.join("/")))
}

/// Whether a menu has anything left to show on this surface — a menu whose every verb
/// [`items_for`] dropped contributes nothing to the bar rather than an empty popup with only its
/// title.
pub fn menu_has_items(menu: &Menu, surface: Surface) -> bool {
    items_for(menu, surface)
        .iter()
        .any(|item| !matches!(item, Item::Separator))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn verbs() -> Vec<Command> {
        all_verbs()
            .into_iter()
            .map(|(command, _)| command)
            .collect()
    }

    #[test]
    fn a_script_finds_a_verb_by_its_english_titles() {
        let sheet = Surface::Document(grind_core::DocumentKind::Spreadsheet);
        let text = Surface::Document(grind_core::DocumentKind::Text);
        let look = |path: &str, surface| {
            let path: Vec<String> = path.split('/').map(str::to_owned).collect();
            find(&path, surface)
        };
        assert_eq!(look("Tools/Languages…", sheet), Ok(Command::Languages));
        assert_eq!(
            look("File/New from Starter/Monthly Budget", text),
            Ok(Command::NewFromBudget)
        );
        assert!(look("Data", sheet).is_err(), "a menu is not a verb");
        assert!(look("Tools/Nothing", sheet).is_err());
    }

    /// The verbs a surface sees in one menu, submenus opened, in order.
    fn flat(list: &'static [Item], surface: Surface) -> Vec<Command> {
        shown(list, surface)
            .into_iter()
            .flat_map(|item| match item {
                Item::Verb { command, .. } => vec![command],
                Item::Separator => vec![],
                Item::Sub { items, .. } => flat(items, surface),
            })
            .collect()
    }

    /// Every list a surface sees: each menu's, and each submenu's within it.
    fn lists(surface: Surface) -> Vec<(&'static str, Vec<Item>)> {
        fn walk(
            label: &'static str,
            items: Vec<Item>,
            surface: Surface,
            out: &mut Vec<(&'static str, Vec<Item>)>,
        ) {
            for item in &items {
                if let Item::Sub { label, items: sub } = item {
                    walk(label, shown(sub, surface), surface, out);
                }
            }
            out.push((label, items));
        }
        let mut out = Vec::new();
        for menu in MENUS {
            walk(menu.title, items_for(menu, surface), surface, &mut out);
        }
        out
    }

    const SURFACES: [Surface; 3] = [
        Surface::Welcome,
        Surface::Document(grind_core::DocumentKind::Spreadsheet),
        Surface::Document(grind_core::DocumentKind::Text),
    ];

    /// Decision 4's rule made mechanical, and the half of it a Linux machine can check: a verb
    /// that is in `ALL` and in no menu is a verb nobody can find. The other half — that every
    /// command has a handler — is `win.rs`'s exhaustive match, which is the compiler's job.
    #[test]
    fn every_command_is_reachable_from_exactly_one_menu_item() {
        let verbs = verbs();
        for command in Command::ALL {
            let found = verbs.iter().filter(|c| *c == command).count();
            assert_eq!(found, 1, "{command:?} appears in {found} menu items");
        }
        assert_eq!(
            verbs.len(),
            Command::ALL.len(),
            "a menu item names a command that is not in ALL"
        );
    }

    /// The ids are derived, so this is really a check that nothing has started writing them
    /// down: two items sharing a `WM_COMMAND` id is the classic Win32 menu bug, and it looks
    /// like one item quietly doing the other's work.
    #[test]
    fn every_command_has_an_id_of_its_own_and_it_round_trips() {
        let mut seen = HashSet::new();
        for command in Command::ALL {
            let id = command.id();
            assert!(
                id >= FIRST_ID,
                "{command:?} would collide with a control id"
            );
            assert!(seen.insert(id), "{command:?} shares an id");
            assert_eq!(command_for(id), Some(*command));
        }
        assert_eq!(command_for(0), None, "a control notification is not a verb");
        assert_eq!(command_for(FIRST_ID - 1), None);
        assert_eq!(command_for(u16::MAX), None);
    }

    /// A spelling popup's rows are numbered by hand, so they must stay clear of every command:
    /// `TrackPopupMenuEx` hands back one number for both.
    /// Grammar is the word processor's alone (`doc/grammar.md`), and its popup rows are numbered
    /// clear of every command and of spelling's.
    #[test]
    fn the_grammar_commands_and_rows_are_the_word_processors() {
        let last = Command::ALL.iter().map(|c| c.id()).max().unwrap();
        assert!(last < GRAMMAR_FIRST_ID);
        const { assert!(SPELLING_FIRST_ID + SPELLING_IDS <= GRAMMAR_FIRST_ID) };
        for id in GRAMMAR_FIRST_ID..GRAMMAR_FIRST_ID + GRAMMAR_IDS {
            assert_eq!(command_for(id), None);
        }
        for command in [
            Command::NextGrammarFinding,
            Command::ToggleGrammar,
            Command::GrammarStyle,
        ] {
            assert!(applies_to(command, grind_core::DocumentKind::Text));
            assert!(!applies_to(command, grind_core::DocumentKind::Spreadsheet));
        }
    }

    #[test]
    fn the_spelling_rows_never_collide_with_a_command() {
        let last = Command::ALL.iter().map(|c| c.id()).max().unwrap();
        assert!(last < SPELLING_FIRST_ID);
        for id in SPELLING_FIRST_ID..SPELLING_FIRST_ID + SPELLING_IDS {
            assert_eq!(command_for(id), None);
        }
        assert!(applies_to(
            Command::NextMisspelling,
            grind_core::DocumentKind::Text
        ));
        for command in [
            Command::NextMisspelling,
            Command::Languages,
            Command::ToggleSpelling,
        ] {
            assert!(applies_to(command, grind_core::DocumentKind::Spreadsheet));
        }
    }

    /// Every kind GNOME's chart dialog offers is an item here, to insert as and to change to,
    /// in `ChartKind::ALL`'s order, and only over the grid.
    #[test]
    fn every_chart_kind_is_an_item_to_insert_as_and_change_to() {
        for (i, kind) in grind_sheet::ChartKind::ALL.into_iter().enumerate() {
            for command in [Command::INSERT_CHART_KINDS[i], Command::CHART_KINDS[i]] {
                let label = label_for(command).expect("in a menu");
                assert!(label.replace('&', "").contains(kind.name()), "{label}");
                assert!(!applies_to(command, grind_core::DocumentKind::Text));
            }
            assert_eq!(
                Command::INSERT_CHART_KINDS[i].inserts_chart_kind(),
                Some(kind)
            );
            assert_eq!(Command::CHART_KINDS[i].chart_kind(), Some(kind));
        }
        assert_eq!(Command::InsertChart.inserts_chart_kind(), None);
        assert_eq!(Command::RestyleChart.chart_kind(), None);
    }

    /// A Win32 menu underlines the letter after `&`, and two items claiming one letter make Alt
    /// navigation ambiguous. Checked **per surface**, over what [`items_for`] shows, since the
    /// grid's *Number Format* and the text pane's *Font* never share a menu.
    #[test]
    fn every_menu_has_distinct_mnemonics() {
        let mnemonic = |label: &str| {
            label
                .split('&')
                .nth(1)
                .and_then(|rest| rest.chars().next())
                .map(|c| c.to_ascii_uppercase())
        };
        let mut titles = HashSet::new();
        for menu in MENUS {
            let title = mnemonic(menu.title).unwrap_or_else(|| panic!("{}", menu.title));
            assert!(titles.insert(title), "two menus answer Alt+{title}");
        }
        for surface in SURFACES {
            for (title, items) in lists(surface) {
                let mut keys = HashSet::new();
                for item in items {
                    let (Item::Verb { label, .. } | Item::Sub { label, .. }) = item else {
                        continue;
                    };
                    let key = mnemonic(label).unwrap_or_else(|| panic!("{label} has no mnemonic"));
                    assert!(
                        keys.insert(key),
                        "{title} on {surface:?}: two items answer {key}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_translated_label_takes_a_letter_nothing_else_answers() {
        let mut taken = Vec::new();
        assert_eq!(with_mnemonic("Neue Tabelle", &mut taken), "&Neue Tabelle");
        assert_eq!(
            with_mnemonic("Neues Textdokument", &mut taken),
            "Neues &Textdokument"
        );
        assert_eq!(with_mnemonic("Nett", &mut taken), "N&ett");
        assert_eq!(with_mnemonic("Übernehmen", &mut taken), "&Übernehmen");
        assert_eq!(with_mnemonic("Ten", &mut taken), "Ten");
        assert_eq!(spoken("&Save\tCtrl+S", &mut taken), "&Save\tCtrl+S");
    }

    /// An accelerator has to name a verb that is really in a menu, or the menu shows a key that
    /// does something the menu cannot.
    #[test]
    fn every_accelerator_names_a_command_that_is_in_a_menu() {
        let verbs = verbs();
        let ctrl = Mods {
            ctrl: true,
            ..Default::default()
        };
        let ctrl_shift = Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        };
        let shift = Mods {
            shift: true,
            ..Default::default()
        };
        let alt_shift = Mods { alt: true, ..shift };
        for (key, mods, want) in [
            (Key::Char('P'), alt_shift, Command::DetailsPane),
            (Key::Up, alt_shift, Command::InsertRows),
            (Key::Down, alt_shift, Command::InsertRowsBelow),
            (Key::Left, alt_shift, Command::InsertCols),
            (Key::Right, alt_shift, Command::InsertColsRight),
            (Key::Char('N'), ctrl, Command::NewSheet),
            (Key::Char('N'), ctrl_shift, Command::NewText),
            (Key::Char('O'), ctrl, Command::Open),
            (Key::Char('S'), ctrl, Command::Save),
            (Key::Char('S'), ctrl_shift, Command::SaveAs),
            (Key::Char('P'), ctrl, Command::Print),
            (Key::Char('P'), ctrl_shift, Command::PrintPreview),
            (Key::Char('Z'), ctrl, Command::Undo),
            (Key::Char('Y'), ctrl, Command::Redo),
            (Key::Char('X'), ctrl, Command::Cut),
            (Key::Char('C'), ctrl, Command::Copy),
            (Key::Char('V'), ctrl, Command::Paste),
            (Key::PageDown, ctrl, Command::SheetNext),
            (Key::PageUp, ctrl, Command::SheetPrevious),
            (Key::F9, Mods::default(), Command::Recalculate),
            (Key::Char('B'), ctrl, Command::Bold),
            (Key::Char('I'), ctrl, Command::Italic),
            (Key::Char('U'), ctrl, Command::Underline),
            (Key::Char('0'), ctrl, Command::Paragraph),
            (Key::Char('1'), ctrl, Command::Heading1),
            (Key::Char('2'), ctrl, Command::Heading2),
            (Key::Char('3'), ctrl, Command::Heading3),
            (Key::Char('O'), ctrl_shift, Command::Outline),
            (Key::Char('K'), ctrl_shift, Command::BlockKindDialog),
            (Key::Char('K'), ctrl, Command::Link),
            (Key::Char('U'), ctrl_shift, Command::ShowSource),
            (Key::Char('F'), ctrl_shift, Command::FunctionList),
            (Key::Char('E'), ctrl_shift, Command::ExplainFormula),
            (Key::Char('L'), ctrl_shift, Command::ToggleFilter),
            (Key::F1, Mods::default(), Command::UserGuide),
            (Key::F8, Mods::default(), Command::CheckDocument),
            (Key::F8, shift, Command::ToggleFindings),
            (Key::F7, Mods::default(), Command::NextMisspelling),
            (Key::F7, shift, Command::ToggleSpelling),
            (Key::F7, ctrl, Command::NextGrammarFinding),
        ] {
            assert_eq!(accelerator(key, mods), Some(want), "{key:?}");
            assert!(verbs.contains(&want), "{want:?} is in no menu");
        }
    }

    /// Alt belongs to the menu bar itself, so no accelerator may claim it — otherwise Alt+F
    /// would do something before the File menu ever opened.
    #[test]
    fn alt_is_left_to_the_menu_bar() {
        let alt = Mods {
            alt: true,
            ctrl: true,
            shift: false,
        };
        for key in [Key::Char('S'), Key::Char('N'), Key::F9, Key::PageDown] {
            assert_eq!(accelerator(key, alt), None, "{key:?}");
        }
    }

    /// A plain letter is text to type, not a command — the failure mode of an accelerator
    /// table that forgets to test its modifiers.
    #[test]
    fn an_unmodified_key_is_not_a_verb() {
        for key in [Key::Char('S'), Key::Char('N'), Key::Left, Key::PageDown] {
            assert_eq!(accelerator(key, Mods::default()), None, "{key:?}");
        }
    }

    /// A verb that means nothing anywhere would be dead weight in the menu; every one must apply
    /// to at least the sheet or the text pane, since those are the only two kinds this shell ever
    /// shows a `Pane` for.
    #[test]
    fn every_command_applies_to_at_least_one_document_kind() {
        use grind_core::DocumentKind::{Spreadsheet, Text};
        for command in Command::ALL {
            assert!(
                applies_to(*command, Spreadsheet) || applies_to(*command, Text),
                "{command:?} applies to neither document type"
            );
        }
    }

    /// Nothing applies to a presentation: this shell never holds a `Pane` for one, so a menu
    /// item that thought otherwise would be untestable by construction.
    #[test]
    fn nothing_applies_to_a_presentation() {
        for command in Command::ALL {
            assert!(!applies_to(
                *command,
                grind_core::DocumentKind::Presentation
            ));
        }
    }

    /// The Format menu's toggles, pickers and Clear, plus the outline dialog, are the text
    /// pane's and only the text pane's — the sheet has no `char_style` and no headings to grey
    /// them into meaning.
    #[test]
    fn formatting_and_the_outline_are_the_text_panes_alone() {
        use grind_core::DocumentKind::{Spreadsheet, Text};
        for command in [
            Command::Code,
            Command::PickFamily,
            Command::PickSize,
            Command::PickHighlight,
            Command::Title,
            Command::Subtitle,
            Command::Paragraph,
            Command::Heading1,
            Command::Heading2,
            Command::Heading3,
            Command::BulletedList,
            Command::NumberedList,
            Command::Outline,
            Command::BlockKindDialog,
            Command::InsertPicture,
            Command::AltText,
            Command::ReplacePicture,
            Command::InsertTable,
            Command::RepeatHeaderRow,
            Command::EqualColumns,
            Command::Bookmark,
            Command::InsertFootnote,
            Command::InsertEndnote,
            Command::EditNote,
            Command::Link,
            Command::RemoveLink,
            Command::ParagraphStyle,
            Command::ParagraphUp,
            Command::ParagraphDown,
            Command::ParagraphDelete,
            Command::ImportMarkdown,
            Command::ExportMarkdown,
            Command::PageSetup,
        ] {
            assert!(applies_to(command, Text), "{command:?}");
            assert!(!applies_to(command, Spreadsheet), "{command:?}");
        }
    }

    /// Recalculate, the four sheet verbs and the three formula verbs are the grid's alone — the
    /// text pane has no sheets and no formulas.
    #[test]
    fn sheet_verbs_are_the_grids_alone() {
        use grind_core::DocumentKind::{Spreadsheet, Text};
        for command in [
            Command::Recalculate,
            Command::FillDown,
            Command::FillRight,
            Command::CopyValue,
            Command::CopyFormatting,
            Command::PasteFormatting,
            Command::FormulaToValue,
            Command::FillAcross,
            Command::InsertChart,
            Command::PreviewChart,
            Command::DeleteChart,
            Command::InsertBarChart,
            Command::InsertLineChart,
            Command::InsertPieChart,
            Command::InsertAreaChart,
            Command::ChartToBar,
            Command::ChartToLine,
            Command::ChartToPie,
            Command::ChartToArea,
            Command::RestyleChart,
            Command::MoveChart,
            Command::ExportChart,
            Command::BordersAll,
            Command::BordersNone,
            Command::HideRows,
            Command::ShowRows,
            Command::HideColumns,
            Command::ShowColumns,
            Command::RowHeight,
            Command::FitColumns,
            Command::FitRows,
            Command::FitSheet,
            Command::FitRows,
            Command::FitSheet,
            Command::FitOnOpen,
            Command::KeepFit,
            Command::ColumnWidth,
            Command::Comment,
            Command::ChooseEntry,
            Command::InsertToday,
            Command::PickDate,
            Command::AcceptEntries,
            Command::DataBars,
            Command::LinkCell,
            Command::FollowLink,
            Command::DefineName,
            Command::RenameName,
            Command::InlineName,
            Command::DeleteName,
            Command::DocumentLocale,
            Command::NormalizeLocale,
            Command::NormalizeLocale,
            Command::FindCalculation,
            Command::TraceDependencies,
            Command::ScratchCalculator,
            Command::Evaluate,
            Command::FunctionList,
            Command::ExplainFormula,
            Command::ToggleFriendly,
            Command::SheetAdd,
            Command::SheetRename,
            Command::SheetDelete,
            Command::SheetHide,
            Command::SheetShow,
            Command::Freeze,
            Command::PrintRange,
            Command::PrintRepeat,
            Command::SheetNext,
            Command::SheetPrevious,
            // In the File menu beside the universal four, and still the grid's: a text
            // document has no cells for fields to land in.
            Command::ImportCsv,
            Command::ImportCsvWith,
            Command::ExportCsv,
            // A cell's currency: the text pane's runs have no number format.
            Command::CurrencyEuro,
            Command::CurrencyDollar,
            Command::CurrencyPound,
            Command::CurrencyMore,
        ] {
            assert!(applies_to(command, Spreadsheet), "{command:?}");
            assert!(!applies_to(command, Text), "{command:?}");
        }
    }

    /// The role overlay is the grid's alone — the text pane has no per-character `CellRole`.
    #[test]
    fn the_role_overlay_is_the_grids_alone() {
        use grind_core::DocumentKind::{Spreadsheet, Text};
        assert!(applies_to(Command::ToggleRoles, Spreadsheet));
        assert!(!applies_to(Command::ToggleRoles, Text));
    }

    /// The name overlay reaches both: a defined name on the grid, a bookmark on the text pane.
    #[test]
    fn the_name_overlay_reaches_both_document_types() {
        use grind_core::DocumentKind::{Spreadsheet, Text};
        assert!(applies_to(Command::ToggleNames, Spreadsheet));
        assert!(applies_to(Command::ToggleNames, Text));
    }

    /// `App::project` and `App::lint` reach both document types, so both panes get the source and
    /// the check.
    #[test]
    fn the_source_and_the_check_reach_both_document_types() {
        use grind_core::DocumentKind::{Spreadsheet, Text};
        for command in [Command::ShowSource, Command::CheckDocument] {
            assert!(applies_to(command, Spreadsheet), "{command:?}");
            assert!(applies_to(command, Text), "{command:?}");
        }
    }

    /// Every command in a menu has a label a context menu can borrow, and it is the bar's own
    /// string.
    #[test]
    fn every_menu_command_has_a_label_and_it_is_the_bars_own() {
        for (command, label) in all_verbs() {
            assert_eq!(label_for(command), Some(label), "{command:?}");
        }
    }

    /// A command in no menu — there are none,
    /// `every_command_is_reachable_from_exactly_one_menu_item` already says so — would have no
    /// label; this is the same answer from the other function.
    #[test]
    fn every_command_has_a_label() {
        for command in Command::ALL {
            assert!(label_for(*command).is_some(), "{command:?}");
        }
    }

    /// The shortcuts list is one line per command that carries an accelerator, name and key both
    /// present and the mnemonic's `&` gone — a keyboard shortcuts window is not itself navigated
    /// by one.
    #[test]
    fn the_shortcuts_list_names_every_accelerator_and_drops_the_mnemonic() {
        let rows = shortcuts();
        assert!(!rows.is_empty(), "no shortcuts at all");
        for row in &rows {
            assert!(!row.contains('&'), "{row}");
            assert!(row.contains('\t'), "{row}");
        }
        assert!(
            rows.iter()
                .any(|row| row.contains("Save") && row.contains("Ctrl+S"))
        );
        // A command with no accelerator — `SheetAdd` has none — contributes no row at all,
        // rather than one with an empty key.
        assert!(
            !rows.iter().any(|row| row.starts_with("Add")),
            "a menu item with no accelerator is not a shortcut"
        );
    }

    fn menu(title: &str) -> &'static Menu {
        MENUS
            .iter()
            .find(|menu| menu.title == title)
            .unwrap_or_else(|| panic!("no menu titled {title}"))
    }

    /// Insert is what goes into the document, and each pane has its own: a chart or a function
    /// into cells, a picture, a table or a bookmark into text.
    #[test]
    fn insert_offers_each_pane_its_own() {
        use grind_core::DocumentKind::{Spreadsheet, Text};
        let grid = flat(menu("&Insert").items, Surface::Document(Spreadsheet));
        let text = flat(menu("&Insert").items, Surface::Document(Text));
        assert!(grid.contains(&Command::InsertBarChart));
        assert!(grid.contains(&Command::FunctionList));
        assert!(!grid.contains(&Command::InsertPicture));
        assert_eq!(
            text,
            [
                Command::InsertRows,
                Command::InsertRowsBelow,
                Command::InsertCols,
                Command::InsertColsRight,
                Command::InsertPicture,
                Command::InsertTable,
                Command::Bookmark,
                Command::InsertFootnote,
                Command::InsertEndnote,
                Command::EditNote,
                Command::Link,
                Command::RemoveLink
            ]
        );
    }

    /// `Sheet` and `Data` are the grid's alone — every one of their verbs answers only to
    /// `Spreadsheet` — so a text document leaves both out of the bar rather than showing them
    /// with nothing clickable in them.
    #[test]
    fn sheet_and_data_vanish_on_the_text_pane() {
        use grind_core::DocumentKind::Text;
        let file = |surface| flat(menu("&File").items, surface);
        assert!(file(Surface::Document(Text)).contains(&Command::PageSetup));
        assert!(!file(Surface::Markdown).iter().any(|c| c.for_paper()));
        assert!(file(Surface::Markdown).contains(&Command::ExportPdf));
        assert!(!menu_has_items(menu("&Sheet"), Surface::Document(Text)));
        assert!(!menu_has_items(menu("&Data"), Surface::Document(Text)));
        assert!(
            items_for(menu("&Sheet"), Surface::Document(Text)).is_empty(),
            "{:?}",
            items_for(menu("&Sheet"), Surface::Document(Text))
        );
        assert!(
            items_for(menu("&Data"), Surface::Document(Text)).is_empty(),
            "{:?}",
            items_for(menu("&Data"), Surface::Document(Text))
        );
    }

    /// `Format` over the grid holds the strip's verbs, grouped by what they set: the text's own
    /// four and its colour at the top, then one submenu per kind of property — and over the text
    /// pane none of the grid's own.
    #[test]
    fn format_on_the_grid_groups_by_object() {
        use grind_core::DocumentKind::{Spreadsheet, Text};
        let over = |kind| flat(menu("F&ormat").items, Surface::Document(kind));
        let subs = |kind| {
            items_for(menu("F&ormat"), Surface::Document(kind))
                .into_iter()
                .filter_map(|item| match item {
                    Item::Sub { label, .. } => Some(label.replace('&', "")),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            subs(Spreadsheet),
            ["Alignment", "Number", "Cells", "Rows and Columns", "Chart"]
        );
        assert_eq!(subs(Text), ["Cells", "Rows and Columns", "Paragraph Style"]);
        let grid = over(Spreadsheet);
        assert_eq!(
            grid[..5],
            [
                Command::Bold,
                Command::Italic,
                Command::Underline,
                Command::Strike,
                Command::PickColor,
            ]
        );
        for command in [
            Command::AlignLeft,
            Command::TextRotation,
            Command::WrapText,
            Command::BordersAll,
            Command::PickBackground,
            Command::NumberFormat,
            Command::CurrencyPound,
            Command::GroupThousands,
            Command::ClearFormatting,
        ] {
            assert!(grid.contains(&command), "{command:?}");
        }
        let text = over(Text);
        assert!(!text.iter().any(|c| c.currency().is_some()));
        for grid_only in [
            Command::AlignLeft,
            Command::PickBackground,
            Command::NumberFormat,
            Command::MoreDecimals,
        ] {
            assert!(!text.contains(&grid_only), "{grid_only:?}");
        }
    }

    /// Find, the two steps and Replace: cells on the grid, text on the page.
    #[test]
    fn find_and_replace_reach_both_document_types() {
        use grind_core::DocumentKind::{Spreadsheet, Text};
        for command in [
            Command::Find,
            Command::FindNext,
            Command::FindPrevious,
            Command::Replace,
        ] {
            assert!(applies_to(command, Text), "{command:?}");
            assert!(applies_to(command, Spreadsheet), "{command:?}");
        }
    }

    /// The four verbs both panes answer, each over its own style.
    #[test]
    fn bold_italic_colour_and_clear_are_both_panes() {
        use grind_core::DocumentKind::{Spreadsheet, Text};
        for command in [
            Command::Bold,
            Command::Italic,
            Command::Underline,
            Command::Strike,
            Command::PickColor,
            Command::ClearFormatting,
        ] {
            assert!(applies_to(command, Text), "{command:?}");
            assert!(applies_to(command, Spreadsheet), "{command:?}");
        }
    }

    #[test]
    fn every_currency_item_names_the_currency_it_writes() {
        for (index, command) in Command::CURRENCIES.iter().enumerate() {
            assert_eq!(command.currency(), Some(index));
            let (symbol, _) = grind_sheet::numfmt::CURRENCIES[index];
            let label = label_for(*command).unwrap();
            assert!(label.contains(&format!("({symbol})")), "{label}");
        }
        assert_eq!(Command::Bold.currency(), None);
    }

    /// `Edit` mixes universal verbs with `Outline`, which is the text pane's alone — so the
    /// menu survives on the grid, minus that one item, rather than vanishing or keeping a verb
    /// with nothing to do.
    #[test]
    fn edit_loses_only_outline_on_the_grid() {
        use grind_core::DocumentKind::Spreadsheet;
        assert!(menu_has_items(
            menu("&Edit"),
            Surface::Document(Spreadsheet)
        ));
        let items = items_for(menu("&Edit"), Surface::Document(Spreadsheet));
        assert!(!items.iter().any(|item| matches!(
            item,
            Item::Verb {
                command: Command::Outline,
                ..
            }
        )));
        assert!(items.iter().any(|item| matches!(
            item,
            Item::Verb {
                command: Command::GoTo,
                ..
            }
        )));
    }

    /// `View` mixes a grid-only toggle (`Cell Roles`) with three universal verbs, so it survives
    /// on the text pane minus that one item — the same shape `Edit` has on the grid.
    #[test]
    fn view_loses_only_cell_roles_on_the_text_pane() {
        use grind_core::DocumentKind::Text;
        assert!(menu_has_items(menu("&View"), Surface::Document(Text)));
        let items = items_for(menu("&View"), Surface::Document(Text));
        assert!(!items.iter().any(|item| matches!(
            item,
            Item::Verb {
                command: Command::ToggleRoles,
                ..
            }
        )));
        assert!(items.iter().any(|item| matches!(
            item,
            Item::Verb {
                command: Command::ToggleNames,
                ..
            }
        )));
    }

    /// Never a leading, trailing, or doubled separator — the visible cost of filtering a menu's
    /// items by hand, and the reason `items_for` cleans them up rather than leaving them for
    /// `AppendMenuW` to draw as dead space.
    #[test]
    fn filtering_never_leaves_a_stray_separator() {
        use grind_core::DocumentKind::{Spreadsheet, Text};
        for kind in [Spreadsheet, Text] {
            for (title, items) in lists(Surface::Document(kind)) {
                assert_ne!(items.first(), Some(&Item::Separator), "{title}: {kind:?}");
                assert_ne!(items.last(), Some(&Item::Separator), "{title}: {kind:?}");
                assert!(
                    !items
                        .windows(2)
                        .any(|pair| pair == [Item::Separator, Item::Separator]),
                    "{title}: {kind:?} has two separators in a row"
                );
            }
        }
    }

    /// A menu keeping every item for a kind is unchanged, order included — the baseline the vanish
    /// and survive tests lean on. Help, both of whose items are about the window.
    #[test]
    fn a_menu_with_nothing_to_drop_is_returned_whole() {
        use grind_core::DocumentKind::{Spreadsheet, Text};
        for kind in [Spreadsheet, Text] {
            assert_eq!(
                items_for(menu("&Help"), Surface::Document(kind)),
                menu("&Help").items.to_vec(),
                "{kind:?}"
            );
        }
    }

    /// File loses the CSV pair over a text document — both the grid's — with no stray separator
    /// left where it was.
    #[test]
    fn the_csv_pair_is_the_grids_and_leaves_the_file_menu_over_a_document_of_text() {
        use grind_core::DocumentKind::{Spreadsheet, Text};
        let over = |kind| {
            items_for(menu("&File"), Surface::Document(kind))
                .into_iter()
                .filter_map(|item| match item {
                    Item::Verb { command, .. } => Some(command),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert!(over(Spreadsheet).contains(&Command::ImportCsv));
        assert!(over(Spreadsheet).contains(&Command::ExportCsv));
        assert!(!over(Text).contains(&Command::ImportCsv));
        assert!(!over(Text).contains(&Command::ExportCsv));
    }

    /// The welcome screen's bar is `File` and `Help` and nothing else — every other menu is made
    /// of verbs that act on a document, and there is none.
    #[test]
    fn the_start_screen_keeps_only_file_and_help() {
        let kept: Vec<&str> = MENUS
            .iter()
            .filter(|menu| menu_has_items(menu, Surface::Welcome))
            .map(|menu| menu.title)
            .collect();
        assert_eq!(kept, vec!["&File", "&Help"]);
    }

    /// With nothing open, File offers making one of each, finding one, and leaving; Save, Save As
    /// and the way back to the welcome screen are dropped, with the separator between Open and
    /// Save.
    #[test]
    fn file_offers_only_the_verbs_that_need_no_document() {
        let items = items_for(menu("&File"), Surface::Welcome);
        let verbs: Vec<Command> = items
            .iter()
            .filter_map(|item| match item {
                Item::Verb { command, .. } => Some(*command),
                _ => None,
            })
            .collect();
        assert_eq!(
            verbs,
            vec![
                Command::NewSheet,
                Command::NewText,
                Command::Open,
                Command::Preferences,
                Command::Exit
            ]
        );
        assert_ne!(items.first(), Some(&Item::Separator));
        assert_ne!(items.last(), Some(&Item::Separator));
    }

    /// The starter items are `grind_open::STARTERS`, one each, under their own titles.
    #[test]
    fn the_starter_items_are_the_starters() {
        assert_eq!(Command::STARTERS.len(), grind_open::STARTERS.len());
        for (command, starter) in Command::STARTERS.iter().zip(&grind_open::STARTERS) {
            let label = label_for(*command).expect("in a menu");
            assert!(
                label.replace('&', "").eq_ignore_ascii_case(starter.title),
                "{label}"
            );
        }
        assert_eq!(Command::NewFromMeeting.starter(), Some(3));
        assert_eq!(Command::NewSheet.starter(), None);
    }

    /// Nothing that reads or writes a document is offered when there is none — a Save on a window
    /// with nothing to save reads as a shell that has not noticed where it is.
    #[test]
    fn no_verb_that_needs_a_document_is_offered_without_one() {
        for command in [
            Command::Save,
            Command::SaveAs,
            Command::Undo,
            Command::Redo,
            Command::Cut,
            Command::Copy,
            Command::Paste,
            Command::GoTo,
            Command::Recalculate,
            Command::ShowSource,
            Command::CheckDocument,
            Command::Welcome,
        ] {
            assert!(!applies(command, Surface::Welcome), "{command:?}");
        }
    }

    /// And the four that do mean something are exactly the three the welcome screen draws as cards
    /// plus the two a window always has. `welcome.rs` names the cards; this is the menu bar
    /// agreeing with it.
    #[test]
    fn the_start_screens_own_verbs_are_offered() {
        for command in [
            Command::NewSheet,
            Command::NewText,
            Command::Open,
            Command::Exit,
            Command::UserGuide,
            Command::Shortcuts,
            Command::About,
        ] {
            assert!(applies(command, Surface::Welcome), "{command:?}");
        }
    }

    /// The separator cleanup holds on the welcome screen too, where more items are dropped than on
    /// either document — which is where a leading or doubled separator would show up first.
    #[test]
    fn the_start_screen_leaves_no_stray_separator() {
        for menu in MENUS {
            let items = items_for(menu, Surface::Welcome);
            assert_ne!(items.first(), Some(&Item::Separator), "{}", menu.title);
            assert_ne!(items.last(), Some(&Item::Separator), "{}", menu.title);
            assert!(
                !items
                    .windows(2)
                    .any(|pair| pair == [Item::Separator, Item::Separator]),
                "{}",
                menu.title
            );
        }
    }
}
