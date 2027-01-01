// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later
//! `grind sheet`'s verbs, and what each takes: one struct a verb, which `run_sheet` hands to the
//! verb's function.

use std::path::PathBuf;

use clap::{Args, Subcommand};

use super::{
    Align, ChartType, FORMULA_SYNTAX, LegendArg, PasteOp, ScaleEnd, SearchArgs, VAlign,
    ValidateAccepts, scale_end, sheet_starter,
};
use crate::{delimiter, locale, paper, style};

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Convert an Excel workbook into an ODF spreadsheet
    ///
    /// Reads `.xlsx` and `.xlsm`; grind does not write Excel files. Nothing is calculated: Excel's
    /// cached values are kept as they are, and `grind sheet recalc` recalculates when you want it
    /// to. The result is an ordinary ODF document, which every other command then works on.
    Import(Import),

    /// Create an empty document
    ///
    /// The file format comes from the extension: .ods writes a zip, .grind the projection, and
    /// anything else — including a name with no extension — one flat XML file that git diff can
    /// read.
    New(New),

    /// Print or set the document's own locale — how it spells its numbers
    ///
    /// `sheet locale book.fods de-DE` makes every number with no format, and every format that
    /// names no locale of its own, read `1.234,5`; a number typed afterwards is read the same
    /// way (`1,5` is one and a half). A format that names its own locale keeps it. `--clear`
    /// takes the document's away again, and with neither it prints the one it has, or `none`,
    /// and beside it a number spelled that way. A number typed in the other spelling where this
    /// one cannot be meant — `1.5` in a German document — is read that way, and `set` says so.
    Locale(Locale),

    /// Spell every number one way: formats in another locale, and numbers stored as text
    ///
    /// Makes every number format whose own locale spells numbers differently follow the
    /// document's (--to sets the document's first), and turns into numbers the text cells
    /// `grind lint` reports as number-as-text — 1,5 in a document that writes 1.5, or 12.5 typed
    /// as text among numbers. Text such as 1.234 is a thousand times different one way or the
    /// other, so it is left as it is and listed. One undo step; --dry-run shows what it would do.
    NormalizeLocale(NormalizeLocale),

    /// Print one cell
    ///
    /// Prints what the cell displays — its number format applied, so a date prints as a
    /// date. `--raw` prints the stored value instead.
    Get(Get),

    /// Print a rectangle of values, tab-separated
    ///
    /// --roles, --names, --formulas and --findings print something else about each cell instead:
    /// what kind of cell it is, which name refers to it, the formula that computes it, and what
    /// `lint` finds wrong with it. None of them changes the file. `--format json` carries every
    /// column at once.
    View(View),

    /// Print the document as its projection — the plain-text form
    ///
    /// The same text a `.grind` file holds, and what each window's source view shows. Every
    /// command here also reads a `.grind` file directly.
    Project(Project),

    /// Check the document for problems
    ///
    /// A cached value that disagrees with its formula, a formula naming a sheet that is gone or
    /// reading a cell that is empty, and anything a `.grind` of the document would leave out, each
    /// with its address. Nothing is written. Exits with status 4 when it finds an error; warnings
    /// and hints do not.
    Lint(Lint),

    /// Set a cell's value or formula
    ///
    /// A leading '=' makes it a formula, in OpenFormula syntax (below), and a leading apostrophe
    /// forces text; otherwise the value is taken as a number, TRUE or FALSE, or text. "-" reads
    /// the value from stdin. `get --formula` prints a formula back as stored.
    ///
    /// Each call reads and rewrites the whole file. For many cells, `paste` writes a rectangle of
    /// tab-separated rows in one call and one undo step — hundreds of times faster than a loop
    /// of `set` — and `grind build` writes a whole document from a script.
    #[command(after_long_help = FORMULA_SYNTAX)]
    Set(Set),

    /// Fill a rectangle from tab-separated rows
    ///
    /// Each cell is read the way `set` reads its value, a formula in OpenFormula syntax (below).
    /// "-" reads the rows from stdin. With --op the pasted numbers are combined with the cells
    /// under them instead, as Paste Special does: `paste book.ods B2:B20 1.05 --op multiply`
    /// raises every price by five per cent. A formula becomes =(…)*1.05; text and empty cells
    /// are left alone. The rows repeat across a range given as the anchor.
    #[command(after_long_help = FORMULA_SYNTAX)]
    Paste(Paste),

    /// Read a CSV or TSV file into the sheet
    ///
    /// The delimiter is sniffed from the file unless you name one, so a comma file, a
    /// semicolon file and a tab file all just open. Quoted fields, doubled quotes, embedded
    /// newlines, CRLF and a byte-order mark are all read; ragged rows land where they fall.
    ///
    /// Each field arrives through the same typing rule as `set`, with four exceptions that
    /// keep a file's own data: `007` stays text rather than becoming 7, `NaN` and `inf` stay
    /// text, a leading `=` stays text unless you pass --formulas, and numbers are read in
    /// --locale's convention, else the document's own, else the setting
    /// locale's, else the system's.
    ///
    /// --dates reads ISO dates and times (2026-03-15, 10:30) as dates and times, and formats
    /// the cells they land in. Only ISO: 15/03/2026 and 03/15/2026 are the same characters
    /// meaning two different days, and guessing which is how a date column gets corrupted.
    ImportCsv(ImportCsv),

    /// Write a range out as CSV or TSV
    ///
    /// What each cell *shows*, so a date leaves as a date and a percentage as a percentage;
    /// --formulas writes the formula instead, in the spelling a formula bar shows. With no
    /// range, everything the sheet uses. Writes to standard output unless --out names a file.
    ///
    /// A field is quoted only when leaving it bare would change what a reader sees — it holds
    /// the delimiter, a quote, a line break, or padding whitespace.
    ///
    /// An Excel workbook (.xlsx) is read as `grind sheet import` reads it, with no file in between;
    /// what did not come across is said on standard error.
    ExportCsv(ExportCsv),

    /// Export the spreadsheet as a PDF, ready to print
    ///
    /// What the file says it prints: its print ranges or else every sheet that is not hidden, on
    /// the page style of each, with its scale, page breaks, repeated rows and columns, header and
    /// footer, and gridlines only where the page style asks for them. A page with nothing on it is
    /// left out. Formulas print the values the file holds; `grind sheet recalc` brings them up to
    /// date.
    ///
    /// A PDF/A-2b file, on A4 unless the file or `--paper` says otherwise. Paper is ISO 216 only:
    /// `a4`, `a5`, `a3-landscape`, …. The same document always writes the same bytes.
    ///
    /// An Excel workbook (.xlsx) is read as `grind sheet import` reads it, with no file in between;
    /// what did not come across is said on standard error.
    ExportPdf(ExportPdf),

    /// Replicate one cell across a rectangle — extend a calculation the way a drag handle
    /// or Ctrl+D/Ctrl+R does
    ///
    /// A formula's relative references shift by each target's offset from `source`; its
    /// absolute ones (`$`) do not move. A plain value is copied as is.
    Fill(Fill),

    /// Sort a range's rows by one or more of its columns
    ///
    /// `sheet sort book.ods A1:D20 C B:desc` orders the rows by column C, rows with the same C by
    /// column B from the largest down. Numbers come before text and text before errors; empty
    /// cells come last either way. Text is ordered the way the document's locale orders it,
    /// ignoring case unless --case is given. One cell sorts the block of filled cells around it.
    /// A first row of text over rows holding numbers is taken as a heading and stays put, unless
    /// --header or --no-header says otherwise. A moved formula keeps pointing at the same places
    /// relative to its row; formulas outside the range are left as they are. A range with merged
    /// cells or a checkbox in it is refused.
    ///
    /// Words with a rank of their own sort by a list that says it: with slow, usable, good and
    /// excellent in the cells named Ratings, `sheet sort book.ods A1:D20 C:desc --order C=Ratings`
    /// puts excellent first. Text that is not in the list comes after what is, either way.
    Sort(Sort),

    /// Insert empty rows above a cell's row, moving everything below down
    ///
    /// Every reference to the rows that move, on any sheet or in a name, follows them, and a
    /// range spanning the new rows grows, as do a filter, a merge and a conditional format. A
    /// sheet with a checkbox or a chart on it, or read by one on another sheet, is refused for now.
    InsertRows(InsertRows),

    /// Delete rows, moving everything below up
    ///
    /// A reference to a deleted cell becomes #REF!, and a range losing rows shrinks.
    DeleteRows(DeleteRows),

    /// Insert empty columns left of a cell's column, moving everything right of it
    ///
    /// The column twin of insert-rows: every reference, filter field and merge follows.
    InsertCols(InsertCols),

    /// Delete columns, moving everything right of them left
    ///
    /// The column twin of delete-rows.
    DeleteCols(DeleteCols),

    /// Extend a range the way dragging its fill handle does, continuing a series
    ///
    /// Each row or column of the range goes on as a series where it defines one: 1, 2 becomes
    /// 3, 4, 5; one date steps by a day; dates on the same day of each month, or on each month's
    /// last day, go on by months. Anything else is repeated, a formula's relative references
    /// shifted. New cells take the number format and style of the cells they continue.
    Extend(Extend),

    /// Evaluate a formula against the document without storing anything
    ///
    /// The address is where the formula would sit, which is what its relative references
    /// are relative to, and the sheet [.A1] means. Prints the value; a formula `set` would
    /// refuse is the same error here.
    #[command(after_long_help = FORMULA_SYNTAX)]
    Eval(Eval),

    /// Clear a cell or a range, leaving it empty
    Clear(Clear),

    /// Set how a cell or range is displayed
    ///
    /// The value never changes — a number format is display only. `general` removes the
    /// format, leaving the plain spelling of the value.
    Format(Format),

    /// Copy one range's look onto another: cell style and number format, values untouched
    ///
    /// `sheet clone-format book.ods A1:B1 A3:D20` gives A3:D20 the bold, colours, borders,
    /// alignment and number formats of A1:B1, the source repeated across a larger target; a
    /// one-cell target (D5, Data.D5) takes the source's size from there. What every window's
    /// Clone Formatting and Paste Formatting do. One undo step.
    CloneFormat(CloneFormat),

    /// Set how a cell or range looks
    ///
    /// Replaces the cell's styling rather than adding to it, so `sheet style A1` with no options
    /// makes A1 plain again; use --show first to read the current styling. The font family cannot
    /// be set.
    Style(Style),

    /// Set the width of a column or a run of columns
    ///
    /// With no length, prints the width of every column in the range that has one of its own —
    /// nothing when all are at the default.
    Width(Width),

    /// Set the height of a row or a run of rows
    ///
    /// Like `width`, addressed by row number: 3, 3:7, or Data.3:7.
    Height(Height),

    /// Fit columns to what they hold, and rows to their text
    ///
    /// `sheet fit book.ods B:D` makes each column wide enough for what it has to hold: every
    /// number, and the labels a cell beside them would cut. A label free to run on into an empty
    /// cell asks for nothing; one far longer than the others in its column is cut, or wraps if its
    /// cell wraps; the first (its header) is cut only past five default columns. A title running
    /// on over cells that share its fill widens them until they hold it. A column that shows
    /// nothing keeps its width. `sheet fit book.ods 3:7` removes those rows' fixed heights, so each
    /// grows to hold what is in it. With no columns or rows named, fits every sheet whole — every
    /// column in use, and every row whose height cuts its wrapped text or leaves two lines spare —
    /// like the windows' Fit Content to Cells. One undo step per sheet. Text is measured in the
    /// Liberation fonts grind ships, which match the widths of the usual spreadsheet fonts.
    Fit(Fit),

    /// Hide — or with --unhide, show — a column or a row, or a run of them
    ///
    /// `sheet hide book.ods B:D` hides columns B through D; `sheet hide book.ods 3:7` hides rows 3
    /// through 7. With nothing named, prints every column and row hidden by hand, on every sheet.
    Hide(Hide),

    /// Freeze the rows above a cell and the columns left of it, so they stay put while the rest
    /// scrolls
    ///
    /// `sheet freeze book.ods B2` keeps row 1 and column A in place; `A2` only the first row, `B1`
    /// only the first column, and `A1` freezes nothing. `Data.B2` freezes another sheet. With no
    /// cell, prints each frozen sheet and the cell it is frozen at.
    Freeze(Freeze),

    /// Print only these ranges of a sheet, each on pages of its own — or with --clear, all of it
    ///
    /// `sheet print-range book.ods A1:F40` leaves everything outside it off the paper; `A:F` takes
    /// whole columns, however long they grow, and `Data.A1:F40` is another sheet's. Several ranges
    /// print one after the other, and replace the ones the sheet had. With no range, prints each
    /// sheet's.
    PrintRange(PrintRange),

    /// Print a run of rows or columns again on every page — or with --clear, on the first only
    ///
    /// `sheet print-repeat book.ods 1` puts the heading row at the top of every page, and `A:B` the
    /// first two columns at its left; `Data.1:2` is another sheet's. A sheet repeats one run of
    /// each. With nothing named, prints what every sheet repeats.
    PrintRepeat(PrintRepeat),

    /// Hide a sheet, so it has no tab — or with --unhide, show it again
    ///
    /// Formulas still use a hidden sheet's cells. The last sheet shown cannot be hidden. With no
    /// sheet named, prints the hidden ones.
    HideSheet(HideSheet),

    /// Merge a range into one cell — or with `--unmerge`, take every merge in it away
    ///
    /// `sheet merge book.ods B2:D2` draws B2's value across B2 to D2; whatever C2 and D2 held
    /// stays, out of sight, and comes back on unmerge. A merge it overlaps is replaced. With no
    /// range, prints every merged range, across every sheet.
    Merge(Merge),

    /// Put a checkbox in a cell, linked to the cell whose TRUE or FALSE it shows and sets —
    /// or tick it, or take it away
    ///
    /// `sheet checkbox book.ods B5 --link E5` draws a checkbox in B5 that is ticked while E5 is
    /// TRUE; `--toggle` ticks or unticks it, which writes E5. With no cell, prints every
    /// checkbox, across every sheet.
    Checkbox(Checkbox),

    /// Put a comment on a cell, read it, or take it away
    ///
    /// `sheet comment book.ods B5 "Check with Ana"` puts one on B5, or gives the one there
    /// another text and keeps its author and date. An author or a date is only written when
    /// `--author` or `--date` says it. With a cell alone, prints its comment; with no cell,
    /// every comment, across every sheet.
    Comment(Comment),

    /// Make a cell's text a link, read where it goes, or make it plain text again
    ///
    /// `sheet link book.ods B5 https://example.org/` links the whole text of B5; an empty cell
    /// says the address, or what `--text` gives it. `#Data.B2` goes to a cell of the document.
    /// Only text can be a link, not a number or a formula. With a cell alone, prints its links;
    /// with no cell, every link, across every sheet. Nothing is opened or fetched.
    Link(Link),

    /// Draw a range differently while a formula is true — a conditional-format rule — or list
    /// or take away a sheet's rules
    ///
    /// `sheet rule book.ods B5:D9 '[.$E5]=TRUE()' --background green` fills B5:D9's rows green
    /// wherever column E is TRUE: the condition is ODF syntax, written from the range's top-left
    /// cell, and moved to every other cell the way a fill moves a formula. A new rule goes
    /// after every rule the sheet has, and the first that holds at a cell is the one drawn.
    /// `--remove 2` takes the sheet's second rule away; `--clear` every rule that touches the
    /// range. With no condition, prints every rule, across every sheet, numbered per sheet.
    Rule(Rule),

    /// Draw a bar behind each number of a range, as long as the number is large — or list, change
    /// or take away a sheet's data bars
    ///
    /// `sheet data-bar book.ods B2:B20` starts every bar at zero and draws the largest number the
    /// whole cell wide; a negative one points the other way in its own colour. Several ranges are
    /// measured together. `--from` and `--to` say what the shortest and the longest bar stand for:
    /// auto, smallest or largest, a number, 10%, 'percentile 10' or '=[.C1]*2' in ODF syntax.
    /// `--edit 2` changes the sheet's second data bar, only in what is given; `--remove 2` takes
    /// it away. Of two on one cell the first is drawn. With no range, prints every data bar,
    /// across every sheet, numbered per sheet.
    DataBar(Box<DataBar>),

    /// Say what may be typed into cells, or list or take away what was said
    ///
    /// `sheet validate book.ods B2:B20 --list red green` offers a list and refuses anything else;
    /// `--from D1:D9` takes the list from cells or a name. `--whole 1..100`, `--date '>=2026-01-01'`
    /// and the others take a test: `1..5`, `not 1..5`, `>=18`, `<0`, `!=7`, each value a number, a
    /// date, a time or a formula in ODF syntax written from the range's top-left cell. What the
    /// cells hold already stays, and only what is typed is asked: a paste goes in as it is. A range
    /// takes its cells from the rules they had. With a range alone, prints the rules on it; with
    /// none, every rule, across every sheet.
    Validate(Validate),

    /// Move a number out of a formula into a named input cell
    ///
    /// The number goes into --to, which must be empty and on the same sheet; --name names that
    /// cell, and the formula reads the name instead of the number. Refused when that would
    /// change what the formula computes. One undo step.
    Extract(Extract),

    /// Define, redefine, rename, inline or delete a named range or expression
    ///
    /// With no target, prints what the name stands for. `sheet info` lists them all.
    Name(Name),

    /// Filter rows by a set of values per column
    ///
    /// `sheet filter book.ods A1:F12 C=Desk C=Lamp` keeps the rows whose column C holds one of
    /// those values and hides the rest. A value is matched exactly against what the cell displays;
    /// `C=` keeps the empty ones. With no range, prints each sheet's filter and the rows it hides.
    Filter(Filter),

    /// Format a range as a table: autofilter, alternating row shading, an optional totals row, and
    /// a named range, in one undo step
    ///
    /// `sheet format-table book.ods A1:D12` bands the range, adds filter buttons on row 1, and
    /// names it `Table1` (or the next unused `TableN`), printing the name. The result is an
    /// ordinary filter, styling and name, so there is no un-format: `sheet filter --clear`, `sheet
    /// style` and `sheet name --delete` undo the parts, or undo the step.
    FormatTable(FormatTable),

    /// Append an empty sheet
    Add(Add),

    /// Rename a sheet
    ///
    /// Every formula, named expression and chart range naming the old sheet follows it, in
    /// one undo step. `sheet info` lists the sheets.
    Rename(Rename),

    /// Move a sheet to another place among the tabs
    ///
    /// `sheet move book.ods Data 1` makes Data the first sheet. Formulas name sheets, so none
    /// changes; a range across sheets covers whichever sheets lie between its ends afterwards.
    Move(Move),

    /// Delete a sheet and everything on it
    ///
    /// The document's last sheet cannot be deleted. Undo brings the cells back.
    Remove(Remove),

    /// Recalculate every formula in the document
    Recalc(Recalc),

    /// Undo the last change recorded in the session
    Undo(Undo),

    /// Redo the last undone change recorded in the session
    Redo(Redo),

    /// Parse a formula and print it back in normalised form
    ///
    /// Stored form brackets its references — =SUM([.B2:.B4]) — and display form, what a
    /// formula bar shows, does not: =SUM(B2:B4). The two convert losslessly, so
    /// --from-display turns a formula written the familiar way into one `set` takes.
    #[command(after_long_help = FORMULA_SYNTAX)]
    Fmt(Fmt),

    /// Print every misspelt word in a text cell, with its cell and where in it the word starts
    ///
    /// Only typed text is checked — never a number, a date or a formula's result. A word any of
    /// the dictionaries knows is accepted, unless --language names one, which is then the only one
    /// checked. Suggestions come from the language the document states, else the one whose
    /// dictionary knows most of its words, which is printed to stderr. Words in your personal
    /// dictionary ($XDG_CONFIG_HOME/grind/words) are accepted; --add puts one there. Nothing is
    /// written to the document.
    Spell(Spell),

    /// Replace one misspelt word in a text cell — what picking a suggestion does
    ///
    /// The word is named as well as placed, so a correction aimed at a cell that has since
    /// changed is refused rather than overwriting whatever is there now. The cell stays text
    /// and keeps its look; one undo step.
    Correct(Correct),

    /// Print every cell holding some text, with its address
    ///
    /// What is searched is what a formula bar shows: a formula in display syntax
    /// (=SUM(B2:B4)), a date in ISO, a number in the document's own spelling. Case is ignored
    /// unless --match-case says otherwise.
    Find(Find),

    /// Replace some text in every cell holding it, as one undo step
    ///
    /// Each changed cell is re-read as if the replaced text had been typed into it, so a
    /// formula stays a formula and a number stays a number. A formula the replace would
    /// break is left alone and named on stderr; the rest is still replaced.
    Replace(Replace),

    /// List every calculated cell in a document — its formula, its result, what it calls
    ///
    /// Plain arithmetic counts: =A1/2 calls no function and is still a calculation.
    Calculations(Calculations),

    /// List the OpenFormula functions grind implements
    ///
    /// One name per line, spelled as a formula calls it; how many of the standard's core set
    /// that is goes to standard error. A name not listed reads #NAME? in a formula.
    ///
    /// --long prints five tab-separated fields per function: the call as the standard writes
    /// it, the same call with readable parameter names, the category, a one-line summary, and
    /// the section of the standard that defines it. --format json gives every function as an
    /// object with those fields (name, syntax, call, category, summary, section), --long or not.
    ///
    /// Reading the syntax: each parameter is a type, then a name. `[ … ]` is optional,
    /// `[ … ]...` may repeat, `{ … } +` is one or more; `A|B` takes either. Number, Integer,
    /// Text and Logical are values, which may be a cell; Reference is a cell or range and
    /// cannot be a constant; NumberSequence and NumberSequenceList take numbers, ranges or
    /// both; Criterion is a value or text such as ">=10"; DateParam is a date. Arguments are
    /// separated by `;`, so
    ///
    ///   SUMIFS( Reference R ; Reference R1 ; Criterion C1 [ ; Reference R2 ; Criterion C2 ]... )
    ///
    /// is called as =SUMIFS([.C2:.C9];[.A2:.A9];"east";[.B2:.B9];">100").
    #[command(after_long_help = FORMULA_SYNTAX)]
    Functions(Functions),

    /// Add a chart — bar, line, pie or area
    ///
    /// `sheet chart-add book.ods --from A1:C5` charts a table the way the windows' Insert Chart
    /// does: a first row of text names the series, a first column of text, dates or a counting
    /// sequence names the categories, and the series run down the columns unless the figures are
    /// wider than they are tall. Any flag below overrides what that reading gave.
    ///
    /// Or spell it out: `sheet chart-add book.ods --type bar --categories B3:B9 --series C3:C9`
    /// adds a bar chart of column C, labelled by column B. Repeat --series for more than one
    /// series (a pie draws the first); each may carry its own name as `range=label-range`, e.g.
    /// `C3:C9=C2:C2`.
    ChartAdd(ChartAdd),

    /// Change what a chart is: its type, its ranges and its axes
    ///
    /// Every flag left off keeps what the chart already has, so
    /// `sheet chart-edit book.ods 0 --type line` changes only the shape. `--series` replaces
    /// the whole list when given at all (repeat it, `RANGE[=LABEL]` each, exactly as
    /// `chart-add` takes them); a colour picked by hand survives for a series still pointing
    /// at the same range. `--categories ''` clears the categories, and the chart keeps its
    /// position and size — that is `chart-reshape`'s.
    ChartEdit(ChartEdit),

    /// List a sheet's charts
    ChartList(ChartList),

    /// Say what a range or a chart is, what is true of it and what can be done with it
    ///
    /// What a window's details pane or inspector shows for a selection: its size, what its
    /// numbers add up to, how many formulas it holds, which of bold, italic, underline,
    /// strikethrough, wrap and the alignments are on, off or mixed, and the verbs that apply,
    /// most likely first. A range of whole columns is A:C, of whole rows 3:5.
    Inspect(Inspect),

    /// List what a cell reads and what reads it
    ///
    /// Two trees, each entry with what it shows. A range is one entry, and opens to the formulas
    /// in it. A cycle is marked where it closes. The answer says when it may be missing cells:
    /// OFFSET and INDIRECT read cells only calculating them knows.
    Dependencies(Dependencies),

    /// Remove a chart
    ChartRemove(ChartRemove),

    /// Save a chart as a picture, SVG or PNG
    ///
    /// The ending of OUT says which: `chart.svg` keeps the text as text, `chart.png` is twice the
    /// chart's size on the sheet. Always on white, in the bundled fonts.
    ChartExport(ChartExport),

    /// Move or resize a chart
    ChartReshape(ChartReshape),

    /// Set a chart's axes or a mark's colour
    ///
    /// `sheet chart-style book.ods 0 --x-axis-label Party --y-axis-label Votes` titles a
    /// chart's axes, and `--y-gridlines true` rules gridlines across it.
    /// `--series-color 0=navy` sets a whole bar or line series' colour, and `--point-color
    /// 0.2=red` one bar of it or one slice of a pie — the third of series 0. Either repeatable
    /// flag with nothing after `=` — `--series-color 0=` — goes back to the default cycle.
    ChartStyle(ChartStyle),
}

#[derive(Args)]
pub(crate) struct Import {
    /// The workbook to read
    pub(crate) input: PathBuf,
    /// Where to write the ODF document: .ods for a package, anything else (.fods by
    /// convention) for one flat XML file
    pub(crate) output: PathBuf,
    /// Overwrite the output if it already exists
    #[arg(long)]
    pub(crate) force: bool,
    /// Fail with status 4, and write nothing, if the conversion lost anything at all — a construct, a
    /// formula, a piece of a format or a look, a defined name, a sheet's spelling. The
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
    /// The document's own locale, e.g. de-DE — how it spells its numbers (`sheet locale`).
    /// Defaults to the setting locale, then the system's (LANG)
    #[arg(long, value_parser = locale)]
    pub(crate) locale: Option<grind_sheet::locale::Locale>,
    /// Start from a ready-made document rather than an empty sheet: budget or
    /// shared-expenses, its formulas calculated
    #[arg(long, value_name = "STARTER", value_parser = sheet_starter)]
    pub(crate) from: Option<&'static grind_open::Starter>,
}

#[derive(Args)]
pub(crate) struct Locale {
    pub(crate) file: PathBuf,
    /// A language, and optionally a country: de-DE, fr, pt-BR
    #[arg(value_parser = locale)]
    pub(crate) tag: Option<grind_sheet::locale::Locale>,
    /// State no locale at all
    #[arg(long, conflicts_with = "tag")]
    pub(crate) clear: bool,
}

#[derive(Args)]
pub(crate) struct NormalizeLocale {
    pub(crate) file: PathBuf,
    /// Set the document's own locale first, e.g. de-DE, or none
    #[arg(long, value_name = "LOCALE")]
    pub(crate) to: Option<String>,
    /// Recalculate the document in the same undo step, unless that would spoil a cell
    #[arg(long)]
    pub(crate) recalc: bool,
}

#[derive(Args)]
pub(crate) struct Get {
    pub(crate) file: PathBuf,
    /// Cell address, e.g. A1 or Data.B2
    pub(crate) address: String,
    /// Print the formula source instead of the value
    #[arg(long)]
    pub(crate) formula: bool,
    /// Print what an editor would show: the text that, set again, changes nothing
    #[arg(long, conflicts_with = "formula")]
    pub(crate) input: bool,
    /// Print a formula's calculated, formatted result rather than its source
    #[arg(long, conflicts_with_all = ["formula", "input"])]
    pub(crate) value: bool,
    /// Print the stored value rather than the formatted display text
    #[arg(long)]
    pub(crate) raw: bool,
}

#[derive(Args)]
pub(crate) struct View {
    pub(crate) file: PathBuf,
    /// Range to print; defaults to everything the sheet uses
    pub(crate) address: Option<String>,
    /// Stop after this many rows
    #[arg(long, default_value_t = 40)]
    pub(crate) max_rows: u32,
    /// Print stored values rather than formatted display text
    #[arg(long)]
    pub(crate) raw: bool,
    /// Print each cell's role: input-named, constant-unnamed, computed-local, …
    #[arg(long, conflicts_with_all = ["raw", "names", "formulas"])]
    pub(crate) roles: bool,
    /// Print the named expression bound to each cell, where one is
    #[arg(long, conflicts_with_all = ["raw", "roles"])]
    pub(crate) names: bool,
    /// Print each cell's formula source rather than its value
    ///
    /// With --names as well, the formula is printed the way a formula bar reads it:
    /// display form with every reference that a name stands for spelled as that name.
    #[arg(long, conflicts_with_all = ["raw", "roles"])]
    pub(crate) formulas: bool,
    /// Print the lint rules each cell breaks, comma-separated, where it breaks any
    ///
    /// Every cell a finding is about, where `lint` reports a group once: each number in a
    /// column of numbers stored as text.
    #[arg(long, conflicts_with_all = ["raw", "roles", "names", "formulas"])]
    pub(crate) findings: bool,
}

#[derive(Args)]
pub(crate) struct Project {
    pub(crate) file: PathBuf,
    /// Print what each stretch of the text is instead: one `kind<TAB>start<TAB>end` line per
    /// token
    ///
    /// What an editor would colour the text by.
    #[arg(long, conflicts_with = "anchors")]
    pub(crate) tokens: bool,
    /// Print where each cell is instead: one `address<TAB>line<TAB>start<TAB>end` line per
    /// address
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
pub(crate) struct Set {
    pub(crate) file: PathBuf,
    /// Cell address, e.g. A1 or Data.B2
    pub(crate) address: String,
    /// The value, or a formula such as '=SUM([.B2:.B4])'; hyphen-leading values are taken
    /// literally, so -1 is a number
    #[arg(allow_hyphen_values = true, required_unless_present = "today")]
    pub(crate) value: Option<String>,
    /// Enter today's date, which stays that date; =TODAY() changes every day
    #[arg(long, conflicts_with_all = ["value", "text", "display"])]
    pub(crate) today: bool,
    /// Store the value as text, whatever it looks like
    #[arg(long, conflicts_with = "display")]
    pub(crate) text: bool,
    /// Read a formula as a formula bar spells it — =SUM(B2:B4), Data.A1 — and store its
    /// OpenFormula form, =SUM([.B2:.B4]); a formula that will not convert is refused
    #[arg(long)]
    pub(crate) display: bool,
    /// Recalculate the document in the same undo step, unless that would spoil a cell
    #[arg(long)]
    pub(crate) recalc: bool,
}

#[derive(Args)]
pub(crate) struct Paste {
    pub(crate) file: PathBuf,
    /// Where the first cell goes, e.g. B2; with --op, a range the rows repeat across
    pub(crate) anchor: String,
    /// Tab-separated rows, one per line, or an HTML table, whose cells are taken as the text
    /// they showed; "-" reads them from stdin
    #[arg(allow_hyphen_values = true)]
    pub(crate) rows: String,
    /// Turn the rows into columns before they land, as Paste Special's Transpose does
    #[arg(long)]
    pub(crate) transpose: bool,
    /// Add, subtract, multiply or divide the cells under the paste by the pasted numbers
    #[arg(long, value_enum)]
    pub(crate) op: Option<PasteOp>,
    /// Read a formula as a formula bar spells it — =SUM(B2:B4), Data.A1 — and store its
    /// OpenFormula form, =SUM([.B2:.B4]); a formula that will not convert is refused
    #[arg(long)]
    pub(crate) display: bool,
    /// Recalculate the document in the same undo step, unless that would spoil a cell
    #[arg(long)]
    pub(crate) recalc: bool,
}

#[derive(Args)]
pub(crate) struct ImportCsv {
    pub(crate) file: PathBuf,
    /// The CSV file to read; "-" reads it from standard input
    pub(crate) source: String,
    /// Where the first field goes, e.g. B2 or Data.A1
    #[arg(long, default_value = "A1")]
    pub(crate) at: String,
    /// Field separator: comma, semicolon, tab, pipe, or a single character. Sniffed from
    /// the file when not given
    #[arg(long, value_parser = delimiter)]
    pub(crate) delimiter: Option<char>,
    /// The character that quotes a field
    #[arg(long, default_value_t = '"')]
    pub(crate) quote: char,
    /// Read numbers the way this locale writes them: 1.234,50 is a number in de-DE
    #[arg(long, value_parser = locale)]
    pub(crate) locale: Option<grind_sheet::locale::Locale>,
    /// Store every field as text, guessing nothing
    #[arg(long)]
    pub(crate) text: bool,
    /// Let a field starting with = become a formula rather than text
    #[arg(long)]
    pub(crate) formulas: bool,
    /// Read ISO dates and times as dates and times, formatting the cells they land in
    #[arg(long)]
    pub(crate) dates: bool,
    /// Drop leading and trailing whitespace from every field
    #[arg(long)]
    pub(crate) trim: bool,
    /// Recalculate the document in the same undo step, unless that would spoil a cell
    #[arg(long)]
    pub(crate) recalc: bool,
}

#[derive(Args)]
pub(crate) struct ExportCsv {
    pub(crate) file: PathBuf,
    /// Cell range, e.g. A1:D20; everything the sheet uses when left out
    pub(crate) address: Option<String>,
    /// Write to this file instead of standard output
    #[arg(long, short)]
    pub(crate) out: Option<PathBuf>,
    /// Field separator: comma, semicolon, tab, pipe, or a single character
    #[arg(long, value_parser = delimiter, default_value = "comma")]
    pub(crate) delimiter: char,
    /// The character that quotes a field
    #[arg(long, default_value_t = '"')]
    pub(crate) quote: char,
    /// Quote every field, not only the ones that need it
    #[arg(long)]
    pub(crate) quote_all: bool,
    /// End every record with CRLF, as RFC 4180 asks
    #[arg(long)]
    pub(crate) crlf: bool,
    /// Start the file with a UTF-8 byte-order mark, which is what Excel looks for
    #[arg(long)]
    pub(crate) bom: bool,
    /// Write formulas where a cell has one, instead of what they computed
    #[arg(long)]
    pub(crate) formulas: bool,
    /// For an Excel workbook: fail with status 4, and write nothing, if anything in it did not come
    /// across
    #[arg(long)]
    pub(crate) strict: bool,
}

#[derive(Args)]
pub(crate) struct ExportPdf {
    pub(crate) file: PathBuf,
    /// Where to write the PDF
    pub(crate) out: PathBuf,
    /// Print only this sheet, by name, even when it is hidden
    #[arg(long, value_name = "NAME")]
    pub(crate) sheet: Option<String>,
    /// Print on this paper instead of the document's own, e.g. a4 or a5-landscape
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
    /// For an Excel workbook: fail with status 4, and write nothing, if anything in it did not come
    /// across
    #[arg(long)]
    pub(crate) strict: bool,
}

#[derive(Args)]
pub(crate) struct Fill {
    pub(crate) file: PathBuf,
    /// The cell whose content is replicated, e.g. A1
    pub(crate) source: String,
    /// Where it lands, e.g. A2:A10 or B1:D1
    pub(crate) address: String,
    /// Recalculate the document in the same undo step, unless that would spoil a cell
    #[arg(long)]
    pub(crate) recalc: bool,
}

#[derive(Args)]
pub(crate) struct Sort {
    pub(crate) file: PathBuf,
    /// The rows to sort, e.g. A1:D20 or Data.A1:D20, or one cell in them
    pub(crate) range: String,
    /// A column to sort by, e.g. C, or C:desc for largest first; repeat for a tie-breaker. With
    /// none, the range's first column.
    pub(crate) keys: Vec<String>,
    /// The range's first row is a heading and stays where it is
    #[arg(long, conflicts_with = "no_header")]
    pub(crate) header: bool,
    /// The range's first row is sorted with the rest
    #[arg(long)]
    pub(crate) no_header: bool,
    /// Sort lower case before upper case, rather than treating them as the same
    #[arg(long)]
    pub(crate) case: bool,
    /// Sort a column's text in the order a list of cells has, e.g. C=Ratings or C=Lists.A1:A4; may
    /// be repeated. C has to be one of the columns sorted by.
    #[arg(long, value_name = "COLUMN=CELLS")]
    pub(crate) order: Vec<String>,
}

#[derive(Args)]
pub(crate) struct InsertRows {
    pub(crate) file: PathBuf,
    /// A cell in the row the new rows go above, e.g. A5 or Sheet2.A5
    pub(crate) at: String,
    /// How many rows
    #[arg(long, default_value_t = 1)]
    pub(crate) count: u32,
}

#[derive(Args)]
pub(crate) struct DeleteRows {
    pub(crate) file: PathBuf,
    /// A cell in the first row to delete, e.g. A5 or Sheet2.A5
    pub(crate) at: String,
    /// How many rows
    #[arg(long, default_value_t = 1)]
    pub(crate) count: u32,
}

#[derive(Args)]
pub(crate) struct InsertCols {
    pub(crate) file: PathBuf,
    /// A cell in the column the new columns go left of, e.g. C1 or Sheet2.C1
    pub(crate) at: String,
    /// How many columns
    #[arg(long, default_value_t = 1)]
    pub(crate) count: u32,
}

#[derive(Args)]
pub(crate) struct DeleteCols {
    pub(crate) file: PathBuf,
    /// A cell in the first column to delete, e.g. C1 or Sheet2.C1
    pub(crate) at: String,
    /// How many columns
    #[arg(long, default_value_t = 1)]
    pub(crate) count: u32,
}

#[derive(Args)]
pub(crate) struct Extend {
    pub(crate) file: PathBuf,
    /// The range to continue, e.g. A1:A2
    pub(crate) range: String,
    /// The last cell to fill to, below, above or beside the range, e.g. A12
    pub(crate) to: String,
    /// Recalculate the document in the same undo step, unless that would spoil a cell
    #[arg(long)]
    pub(crate) recalc: bool,
}

#[derive(Args)]
pub(crate) struct Eval {
    pub(crate) file: PathBuf,
    /// Cell address the formula would live at, e.g. B5 or Data.B5
    pub(crate) address: String,
    /// The formula, in OpenFormula syntax, e.g. '=SUM([.B2:.B4])'
    #[arg(allow_hyphen_values = true)]
    pub(crate) formula: String,
    /// Read the formula as a formula bar spells it — =SUM(B2:B4) — rather than as stored
    #[arg(long)]
    pub(crate) display: bool,
    /// Take the formula apart: every sub-expression on its own line, indented by depth,
    /// with what it comes to in place ("not evaluated" for a branch not taken)
    #[arg(long)]
    pub(crate) trace: bool,
    /// What if a cell held something else: ADDRESS=VALUE, read as typing VALUE into that
    /// cell would read it, for this evaluation only (repeatable; an empty VALUE is a blank)
    #[arg(
        long = "with",
        value_name = "ADDRESS=VALUE",
        allow_hyphen_values = true
    )]
    pub(crate) with: Vec<String>,
    /// Lay the formula out over several lines, nesting indented, in display syntax; with
    /// --trace, each line's answer beside it. Read-only: nothing stored is laid out
    #[arg(long)]
    pub(crate) pretty: bool,
    /// The width --pretty lays out to, in characters
    #[arg(long, default_value_t = 60, requires = "pretty")]
    pub(crate) width: usize,
}

#[derive(Args)]
pub(crate) struct Clear {
    pub(crate) file: PathBuf,
    /// Cell address or range, e.g. A1 or B2:D40
    pub(crate) address: String,
    /// Remove only the formula, keeping the value it last computed (one cell)
    #[arg(long)]
    pub(crate) formula_only: bool,
}

#[derive(Args)]
pub(crate) struct Format {
    pub(crate) file: PathBuf,
    /// Cell address or range, e.g. B2:B40 or Data.C:C
    pub(crate) address: String,
    /// How to display it
    #[arg(value_enum, required_unless_present = "show", conflicts_with = "show")]
    pub(crate) style: Option<super::Style>,
    /// Digits after the decimal point, for number, percent and currency
    #[arg(long, default_value_t = 2)]
    pub(crate) decimals: u8,
    /// Group thousands, e.g. 1,234,567
    #[arg(long)]
    pub(crate) grouping: bool,
    /// Currency symbol — written before the amount for $ and £, after it for € and the rest
    #[arg(long, default_value = grind_sheet::numfmt::DEFAULT_CURRENCY)]
    pub(crate) symbol: String,
    /// Locale for the decimal and grouping characters, e.g. de-DE. Defaults to the
    /// document's own (`sheet locale`), then the setting locale, then the system's
    /// (LANG), then none.
    #[arg(long, value_parser = locale)]
    pub(crate) locale: Option<grind_sheet::locale::Locale>,
    /// Print the format of one cell instead of setting one
    #[arg(long, conflicts_with_all = ["decimals", "grouping", "symbol", "locale"])]
    pub(crate) show: bool,
}

#[derive(Args)]
pub(crate) struct CloneFormat {
    pub(crate) file: PathBuf,
    /// The range whose look is copied, e.g. A1:B1 or Data.A1
    pub(crate) source: String,
    /// Where it goes, e.g. A3:D20, or one cell to start from
    pub(crate) target: String,
}

#[derive(Args)]
pub(crate) struct Style {
    pub(crate) file: PathBuf,
    /// Cell address or range, e.g. A1:D1 or Data.B:B
    pub(crate) address: String,
    /// Print the styling of one cell instead of setting any
    #[arg(long, conflicts_with_all = [
        "bold", "italic", "underline", "strike", "color", "background", "align", "valign",
        "wrap", "size", "border", "indent", "rotate",
    ])]
    pub(crate) show: bool,
    #[arg(long)]
    pub(crate) bold: bool,
    #[arg(long)]
    pub(crate) italic: bool,
    /// Underline the text
    #[arg(long)]
    pub(crate) underline: bool,
    /// Strike the text through
    #[arg(long)]
    pub(crate) strike: bool,
    /// Text colour: a palette name (navy, red, silver, …) or #rrggbb
    #[arg(long, value_parser = style::color)]
    pub(crate) color: Option<String>,
    /// Cell background: a palette name, #rrggbb, or "transparent"
    #[arg(long, value_parser = style::color)]
    pub(crate) background: Option<String>,
    /// Horizontal alignment
    #[arg(long, value_enum)]
    pub(crate) align: Option<Align>,
    /// Vertical alignment
    #[arg(long, value_enum)]
    pub(crate) valign: Option<VAlign>,
    /// Wrap text at the cell edge
    #[arg(long)]
    pub(crate) wrap: bool,
    /// Font size, e.g. 14pt
    #[arg(long)]
    pub(crate) size: Option<String>,
    /// Border on every edge, as width, line and colour: "0.5pt solid navy"
    #[arg(long, value_parser = style::border)]
    pub(crate) border: Option<String>,
    /// Indent the text from the cell's left edge: an ODF length, e.g. 0.5cm
    #[arg(long)]
    pub(crate) indent: Option<String>,
    /// Turn the text anticlockwise by this many degrees, e.g. 45 or 90
    #[arg(long)]
    pub(crate) rotate: Option<String>,
}

#[derive(Args)]
pub(crate) struct Width {
    pub(crate) file: PathBuf,
    /// A column or a run of them: B, B:D, or Data.B:D
    pub(crate) columns: String,
    /// An ODF length: 2.5cm, 64pt, 0.9in. Omit to print.
    pub(crate) length: Option<String>,
    /// Back to the default width
    #[arg(long, conflicts_with = "length")]
    pub(crate) clear: bool,
}

#[derive(Args)]
pub(crate) struct Height {
    pub(crate) file: PathBuf,
    /// A row or a run of them: 3, 3:7, or Data.3:7
    pub(crate) rows: String,
    /// An ODF length: 0.5cm, 14pt. Omit to print.
    pub(crate) length: Option<String>,
    /// Back to the default height
    #[arg(long, conflicts_with = "length")]
    pub(crate) clear: bool,
}

#[derive(Args)]
pub(crate) struct Fit {
    pub(crate) file: PathBuf,
    /// A column or a run of them (B, B:D, Data.B:D), or a row or a run (3, 3:7, Data.3:7)
    pub(crate) tracks: Option<String>,
}

#[derive(Args)]
pub(crate) struct Hide {
    pub(crate) file: PathBuf,
    /// A column or a run of them (B, B:D, Data.B:D), or a row or a run (3, 3:7, Data.3:7)
    pub(crate) tracks: Option<String>,
    /// Show it again instead of hiding it
    #[arg(long)]
    pub(crate) unhide: bool,
}

#[derive(Args)]
pub(crate) struct Freeze {
    pub(crate) file: PathBuf,
    /// The first cell that scrolls (B2, Data.B2)
    pub(crate) at: Option<String>,
}

#[derive(Args)]
pub(crate) struct PrintRange {
    pub(crate) file: PathBuf,
    /// What prints: A1:F40, A:F, Data.A1:F40
    pub(crate) ranges: Vec<String>,
    /// Print the whole of this sheet again
    #[arg(long, value_name = "SHEET", conflicts_with = "ranges")]
    pub(crate) clear: Option<String>,
}

#[derive(Args)]
pub(crate) struct PrintRepeat {
    pub(crate) file: PathBuf,
    /// A row or a run of them (1, 1:2, Data.1:2), or a column or a run (A, A:B)
    pub(crate) tracks: Option<String>,
    /// Repeat no row and no column of this sheet
    #[arg(long, value_name = "SHEET", conflicts_with = "tracks")]
    pub(crate) clear: Option<String>,
}

#[derive(Args)]
pub(crate) struct HideSheet {
    pub(crate) file: PathBuf,
    /// The sheet, by name
    pub(crate) sheet: Option<String>,
    /// Show it again instead of hiding it
    #[arg(long)]
    pub(crate) unhide: bool,
}

#[derive(Args)]
pub(crate) struct Merge {
    pub(crate) file: PathBuf,
    /// A range: B2:D2, or Data.A4:A6
    pub(crate) range: Option<String>,
    /// Take away every merge the range overlaps instead
    #[arg(long)]
    pub(crate) unmerge: bool,
}

#[derive(Args)]
pub(crate) struct Checkbox {
    pub(crate) file: PathBuf,
    /// The cell it is drawn in: B5, or Data.B5
    pub(crate) cell: Option<String>,
    /// The cell it is linked to: E5, or Data.E5. Without one, it holds its own state
    #[arg(long, conflicts_with_all = ["remove", "toggle"])]
    pub(crate) link: Option<String>,
    /// The text drawn beside the box
    #[arg(long, conflicts_with_all = ["remove", "toggle"])]
    pub(crate) label: Option<String>,
    /// Tick it if it is not ticked, untick it if it is
    #[arg(long, conflicts_with = "remove")]
    pub(crate) toggle: bool,
    /// Take it away
    #[arg(long)]
    pub(crate) remove: bool,
}

#[derive(Args)]
pub(crate) struct Comment {
    pub(crate) file: PathBuf,
    /// The cell it is on: B5, or Data.B5
    pub(crate) cell: Option<String>,
    /// What it says; a line break starts a new paragraph
    pub(crate) text: Option<String>,
    /// Who wrote it; an empty name takes the author away
    #[arg(long, requires = "cell")]
    pub(crate) author: Option<String>,
    /// When, as 2026-03-04T09:30:00; an empty one takes the date away
    #[arg(long, requires = "cell")]
    pub(crate) date: Option<String>,
    /// Keep it open on the sheet
    #[arg(long, requires = "cell", conflicts_with = "hide")]
    pub(crate) show: bool,
    /// Show it only when its cell is pointed at
    #[arg(long, requires = "cell")]
    pub(crate) hide: bool,
    /// Take it away
    #[arg(long, requires = "cell", conflicts_with_all = ["text", "author", "date", "show", "hide"])]
    pub(crate) remove: bool,
}

#[derive(Args)]
pub(crate) struct Link {
    pub(crate) file: PathBuf,
    /// The cell: B5, or Data.B5
    pub(crate) cell: Option<String>,
    /// Where it goes: an address, or `#` and a cell, a sheet or a name of the document
    pub(crate) address: Option<String>,
    /// What the cell says
    #[arg(long, requires = "address")]
    pub(crate) text: Option<String>,
    /// Make it plain text again
    #[arg(long, requires = "cell", conflicts_with_all = ["address", "text"])]
    pub(crate) remove: bool,
}

#[derive(Args)]
pub(crate) struct Rule {
    pub(crate) file: PathBuf,
    /// A range: B5:D9, or Data.B5:D9 — or with `--remove`, a sheet name
    pub(crate) range: Option<String>,
    /// The condition, in ODF syntax: '[.$E5]=TRUE()' (a leading = is allowed)
    pub(crate) condition: Option<String>,
    /// Take the rule with this number (as listed) off the range's sheet
    #[arg(long, conflicts_with_all = ["condition", "clear"])]
    pub(crate) remove: Option<usize>,
    /// Take away every rule on the range's sheet that touches the range
    #[arg(long, conflicts_with = "condition")]
    pub(crate) clear: bool,
    #[arg(long)]
    pub(crate) bold: bool,
    #[arg(long)]
    pub(crate) italic: bool,
    /// Underline the text
    #[arg(long)]
    pub(crate) underline: bool,
    /// Strike the text through
    #[arg(long)]
    pub(crate) strike: bool,
    /// Text colour: a palette name (navy, red, silver, …) or #rrggbb
    #[arg(long, value_parser = style::color)]
    pub(crate) color: Option<String>,
    /// Cell background: a palette name, #rrggbb, or "transparent"
    #[arg(long, value_parser = style::color)]
    pub(crate) background: Option<String>,
    /// Font size, e.g. 14pt
    #[arg(long)]
    pub(crate) size: Option<String>,
    /// Border on every edge, as width, line and colour: "0.5pt solid navy"
    #[arg(long, value_parser = style::border)]
    pub(crate) border: Option<String>,
}

#[derive(Args)]
pub(crate) struct DataBar {
    pub(crate) file: PathBuf,
    /// Ranges: B2:B20, B:B, or Data.B2:B20 — or with `--edit` or `--remove`, a sheet name
    pub(crate) ranges: Vec<String>,
    /// A data bar for each column by itself, without its heading and totals; one cell of a table
    /// stands for its whole column
    #[arg(long, conflicts_with = "remove")]
    pub(crate) by_column: bool,
    /// Change the data bar with this number (as listed)
    #[arg(long, value_name = "NUMBER")]
    pub(crate) edit: Option<usize>,
    /// Take away the data bar with this number (as listed)
    #[arg(long, value_name = "NUMBER", conflicts_with_all = ["edit", "color", "negative", "from", "to", "axis", "axis_color", "shortest", "longest", "solid", "gradient", "no_number", "number"])]
    pub(crate) remove: Option<usize>,
    /// The bars' colour: a palette name (navy, red, silver, …) or #rrggbb
    #[arg(long, value_parser = style::color)]
    pub(crate) color: Option<String>,
    /// The colour of a negative number's bar, or "same"
    #[arg(long, value_parser = negative)]
    pub(crate) negative: Option<String>,
    /// What the shortest bar stands for
    #[arg(long, value_name = "END", allow_hyphen_values = true)]
    pub(crate) from: Option<String>,
    /// What the longest bar stands for
    #[arg(long, value_name = "END", allow_hyphen_values = true)]
    pub(crate) to: Option<String>,
    /// Where the bars start: at zero, in the middle of the cell, or with "none" at the left edge,
    /// negative ones too
    #[arg(long, value_parser = ["automatic", "middle", "none"])]
    pub(crate) axis: Option<String>,
    /// The colour of the line where they start
    #[arg(long, value_parser = style::color)]
    pub(crate) axis_color: Option<String>,
    /// The length of the shortest bar in percent of the cell, for bars without an axis
    #[arg(long, value_name = "PERCENT")]
    pub(crate) shortest: Option<f64>,
    /// The length of the longest
    #[arg(long, value_name = "PERCENT")]
    pub(crate) longest: Option<f64>,
    /// One colour from end to end
    #[arg(long, conflicts_with = "gradient")]
    pub(crate) solid: bool,
    /// Lighter towards the end, as a new one is
    #[arg(long)]
    pub(crate) gradient: bool,
    /// Draw the bar alone, without the number
    #[arg(long, conflicts_with = "number")]
    pub(crate) no_number: bool,
    /// Draw the number too, as a new one does
    #[arg(long)]
    pub(crate) number: bool,
}

fn negative(value: &str) -> Result<String, String> {
    if value == "same" {
        return Ok(value.to_owned());
    }
    style::color(value)
}

#[derive(Args)]
pub(crate) struct Validate {
    pub(crate) file: PathBuf,
    /// A range: B2:B20, B:B, or Data.B2:B20
    pub(crate) range: Option<String>,
    #[command(flatten)]
    pub(crate) accepts: Box<ValidateAccepts>,
    /// What to say to anything else, in place of a sentence that says what is accepted
    #[arg(long, value_name = "TEXT", requires = "accepts")]
    pub(crate) error: Option<String>,
    /// The title of that
    #[arg(long, value_name = "TEXT", requires = "accepts")]
    pub(crate) error_title: Option<String>,
    /// Let anything in, and only say so
    #[arg(long, requires = "accepts")]
    pub(crate) warn: bool,
    /// What to say while such a cell is selected
    #[arg(long, value_name = "TEXT", requires = "accepts")]
    pub(crate) help_text: Option<String>,
    /// The title of that
    #[arg(long, value_name = "TEXT", requires = "accepts")]
    pub(crate) help_title: Option<String>,
    /// Have LibreOffice's Mark Invalid Data count an empty cell too
    #[arg(long, requires = "accepts")]
    pub(crate) no_empty: bool,
    /// Offer the list in alphabetical order
    #[arg(long, requires = "accepts", conflicts_with = "no_dropdown")]
    pub(crate) sorted: bool,
    /// Do not offer the list; it still says what is accepted
    #[arg(long, requires = "accepts")]
    pub(crate) no_dropdown: bool,
    /// Let the range hold anything again
    #[arg(long, requires = "range", conflicts_with = "accepts")]
    pub(crate) clear: bool,
}

#[derive(Args)]
pub(crate) struct Extract {
    pub(crate) file: PathBuf,
    /// The cell whose formula holds the number
    pub(crate) cell: String,
    /// The number as the formula writes it, e.g. 0.19 or 5%
    pub(crate) number: String,
    /// The empty cell the number moves to
    #[arg(long)]
    pub(crate) to: String,
    /// What to call it
    #[arg(long)]
    pub(crate) name: String,
    /// Which occurrence, counting from 1, when the formula has the number more than once
    #[arg(long)]
    pub(crate) nth: Option<usize>,
}

#[derive(Args)]
pub(crate) struct Name {
    pub(crate) file: PathBuf,
    /// The name, as a formula would spell it: a letter or _, then letters, digits or _
    pub(crate) name: String,
    /// An address (`Data.B2:C9`), or an expression when it starts with `=`
    /// (`=SUM([$Data.$B$2:.$B$9])`). Omit to print the current definition.
    pub(crate) target: Option<String>,
    /// Delete the name instead
    #[arg(long, conflicts_with = "target")]
    pub(crate) delete: bool,
    /// Rename it, and every formula and every other name that uses it — one undo step
    #[arg(long, value_name = "NEW", conflicts_with_all = ["target", "delete"])]
    pub(crate) rename: Option<String>,
    /// Write what it stands for into every formula and name that uses it, then delete it —
    /// one undo step
    #[arg(long, conflicts_with_all = ["target", "delete", "rename"])]
    pub(crate) inline: bool,
}

#[derive(Args)]
pub(crate) struct Filter {
    pub(crate) file: PathBuf,
    /// The filtered range, header row included: A1:F12, or Data.A1:F12. With --clear,
    /// any address on the sheet whose filter is to go.
    pub(crate) range: Option<String>,
    /// A column and one value it keeps, C=Desk, or how its numbers compare: 'C>5000',
    /// 'C>1000<5000', 'C<>0', 'B>=2026-01-01'. Repeat for more values or more columns.
    pub(crate) keep: Vec<String>,
    /// Remove the filter instead
    #[arg(long)]
    pub(crate) clear: bool,
    /// The range's first row is data rather than a heading
    #[arg(long)]
    pub(crate) no_header: bool,
}

#[derive(Args)]
pub(crate) struct FormatTable {
    pub(crate) file: PathBuf,
    /// The table's range, header row included: A1:D12, or Data.A1:D12
    pub(crate) range: String,
    /// The range's first row is data rather than a heading
    #[arg(long)]
    pub(crate) no_header: bool,
    /// Append a totals row: the aggregate under every column it can answer for, its own
    /// word in the first. Bare --totals is a sum; name one of sum, average, count,
    /// count-numbers, min, max, stdev, var for the rest
    #[arg(long, num_args = 0..=1, default_missing_value = "sum")]
    pub(crate) totals: Option<grind_sheet::TotalsFunction>,
    /// The named range to create; default is the next unused Table1, Table2, …
    #[arg(long)]
    pub(crate) name: Option<String>,
}

#[derive(Args)]
pub(crate) struct Add {
    pub(crate) file: PathBuf,
    /// The new sheet's name, unique in the document; default is the first unused Sheet1,
    /// Sheet2, … — what every window's Add Sheet calls it
    pub(crate) name: Option<String>,
}

#[derive(Args)]
pub(crate) struct Rename {
    pub(crate) file: PathBuf,
    /// The sheet to rename
    pub(crate) sheet: String,
    /// Its new name
    pub(crate) name: String,
}

#[derive(Args)]
pub(crate) struct Move {
    pub(crate) file: PathBuf,
    /// The sheet to move
    pub(crate) sheet: String,
    /// Where it goes, counting the first sheet as 1
    pub(crate) position: usize,
}

#[derive(Args)]
pub(crate) struct Remove {
    pub(crate) file: PathBuf,
    /// The sheet to delete
    pub(crate) sheet: String,
}

#[derive(Args)]
pub(crate) struct Recalc {
    pub(crate) file: PathBuf,
}

#[derive(Args)]
pub(crate) struct Undo {
    pub(crate) file: PathBuf,
}

#[derive(Args)]
pub(crate) struct Redo {
    pub(crate) file: PathBuf,
}

#[derive(Args)]
pub(crate) struct Fmt {
    /// The formula, e.g. '=SUM([.A1:.A2])'
    #[arg(allow_hyphen_values = true)]
    pub(crate) formula: String,
    /// Print it in display form, without the brackets
    #[arg(long, conflicts_with_all = ["from_display", "friendly"])]
    pub(crate) display: bool,
    /// Read display form and print the stored form
    #[arg(long, conflicts_with = "friendly")]
    pub(crate) from_display: bool,
    /// Print it for reading: full function names, one argument per line once it is too wide,
    /// each argument labelled with its parameter. For reading only; it cannot be typed back in
    #[arg(long)]
    pub(crate) friendly: bool,
    /// With --friendly, keep it on one line however wide it gets — what a formula bar
    /// shows, as against the multi-line explanation
    #[arg(long, requires = "friendly")]
    pub(crate) inline: bool,
}

#[derive(Args)]
pub(crate) struct Spell {
    #[arg(required_unless_present = "add")]
    pub(crate) file: Option<PathBuf>,
    /// Cells to check, e.g. B2:D9 or Sheet2.A1 — on every sheet checked when unqualified,
    /// everywhere when left out
    pub(crate) range: Option<String>,
    /// Check only this sheet, by name
    #[arg(long, value_name = "NAME")]
    pub(crate) sheet: Option<String>,
    /// The language to check in: en, de, fr, es, it, pt or pl, or any tag of one (de-AT,
    /// en_GB.UTF-8)
    #[arg(long, value_name = "LANG")]
    pub(crate) language: Option<String>,
    /// Print what each word might have been, best first
    #[arg(long)]
    pub(crate) suggest: bool,
    /// Add a word to your own list instead of checking anything
    #[arg(long, value_name = "WORD", conflicts_with_all = ["range", "sheet", "language", "suggest"])]
    pub(crate) add: Option<String>,
}

#[derive(Args)]
pub(crate) struct Correct {
    pub(crate) file: PathBuf,
    /// The cell, e.g. B4 or Sheet2.B4
    pub(crate) address: String,
    /// The word that is there now
    pub(crate) word: String,
    /// What it should be
    pub(crate) with: String,
    /// Where the word starts, in characters, as `sheet spell` prints it — the first time
    /// the word occurs in the cell when left out
    #[arg(long, value_name = "N")]
    pub(crate) at: Option<usize>,
}

#[derive(Args)]
pub(crate) struct Find {
    pub(crate) file: PathBuf,
    #[arg(allow_hyphen_values = true)]
    pub(crate) needle: String,
    #[command(flatten)]
    pub(crate) search: SearchArgs,
}

#[derive(Args)]
pub(crate) struct Replace {
    pub(crate) file: PathBuf,
    #[arg(allow_hyphen_values = true)]
    pub(crate) needle: String,
    #[arg(allow_hyphen_values = true)]
    pub(crate) replacement: String,
    #[command(flatten)]
    pub(crate) search: SearchArgs,
    /// Recalculate the document in the same undo step, unless that would spoil a cell
    #[arg(long)]
    pub(crate) recalc: bool,
}

#[derive(Args)]
pub(crate) struct Calculations {
    pub(crate) file: PathBuf,
    /// Only cells whose sheet, address, formula or function names contain this
    #[arg(long, value_name = "TEXT")]
    pub(crate) filter: Option<String>,
}

#[derive(Args)]
pub(crate) struct Functions {
    /// Print each one's syntax, a readable call, its category, summary and section
    #[arg(long)]
    pub(crate) long: bool,
    /// Only functions whose name contains this
    #[arg(long, value_name = "TEXT")]
    pub(crate) filter: Option<String>,
}

#[derive(Args)]
pub(crate) struct ChartAdd {
    pub(crate) file: PathBuf,
    /// A table to chart, read the way Insert Chart reads one; `--series` is then optional
    #[arg(long, value_name = "RANGE")]
    pub(crate) from: Option<String>,
    /// Bar, line, pie or area; with `--from`, defaults to what the table suggests
    #[arg(value_enum, long)]
    pub(crate) r#type: Option<ChartType>,
    /// The range naming each category (the x axis), e.g. B3:B9
    #[arg(long)]
    pub(crate) categories: Option<String>,
    /// A series' values, optionally followed by `=label-range` — repeat for more than
    /// one series. Required unless `--from` is given; given, these replace its series
    #[arg(long = "series", value_name = "RANGE[=LABEL]")]
    pub(crate) series: Vec<String>,
    /// Which way a pie runs from twelve o'clock (default true)
    #[arg(long, value_name = "BOOL")]
    pub(crate) clockwise: Option<bool>,
    /// Draw the categories from the right, the last one on the left; with `--from`, true
    /// when the table lists its dates newest first
    #[arg(long, value_name = "BOOL")]
    pub(crate) reversed: Option<bool>,
    /// The chart's own title; with `--from`, a single series' name is the default
    #[arg(long, value_name = "TEXT")]
    pub(crate) title: Option<String>,
    /// Where the legend sits, or none; defaults to the end when there is more than one
    /// series to tell apart, or a pie's slices
    #[arg(value_enum, long)]
    pub(crate) legend: Option<LegendArg>,
    /// Which sheet the ranges (and the chart itself) are on; defaults to the first
    #[arg(long)]
    pub(crate) sheet: Option<String>,
    #[arg(long, default_value = "1cm")]
    pub(crate) x: String,
    #[arg(long, default_value = "1cm")]
    pub(crate) y: String,
    #[arg(long, default_value = "10cm")]
    pub(crate) width: String,
    #[arg(long, default_value = "8cm")]
    pub(crate) height: String,
    /// The x axis' own title
    #[arg(long, value_name = "TEXT")]
    pub(crate) x_axis_label: Option<String>,
    /// The y axis' own title
    #[arg(long, value_name = "TEXT")]
    pub(crate) y_axis_label: Option<String>,
    /// Draw the category names along the x axis (default true)
    #[arg(long, value_name = "BOOL")]
    pub(crate) x_tick_labels: Option<bool>,
    /// Draw the value scale along the y axis (default true)
    #[arg(long, value_name = "BOOL")]
    pub(crate) y_tick_labels: Option<bool>,
    /// Rule gridlines up from the x axis (default false)
    #[arg(long, value_name = "BOOL")]
    pub(crate) x_gridlines: Option<bool>,
    /// Rule gridlines across from the y axis (default false)
    #[arg(long, value_name = "BOOL")]
    pub(crate) y_gridlines: Option<bool>,
    /// Start the y axis at this value; `auto` leaves it to the data
    #[arg(long, value_name = "NUMBER", value_parser = scale_end, allow_hyphen_values = true)]
    pub(crate) y_min: Option<ScaleEnd>,
    /// End the y axis at this value; `auto` leaves it to the data
    #[arg(long, value_name = "NUMBER", value_parser = scale_end, allow_hyphen_values = true)]
    pub(crate) y_max: Option<ScaleEnd>,
    /// Count the y axis in powers of ten (default false)
    #[arg(long, value_name = "BOOL")]
    pub(crate) y_log: Option<bool>,
}

#[derive(Args)]
pub(crate) struct ChartEdit {
    pub(crate) file: PathBuf,
    /// The chart's position in `chart-list`, 0-based
    pub(crate) index: usize,
    /// Defaults to the first
    #[arg(long)]
    pub(crate) sheet: Option<String>,
    #[arg(value_enum, long)]
    pub(crate) r#type: Option<ChartType>,
    /// The range naming each category (the x axis); pass an empty string to clear it
    #[arg(long)]
    pub(crate) categories: Option<String>,
    /// A series' values, optionally followed by `=label-range` — repeat for more than
    /// one series. Given at all, these replace every series the chart had.
    #[arg(long = "series", value_name = "RANGE[=LABEL]")]
    pub(crate) series: Vec<String>,
    /// Which way a pie runs from twelve o'clock
    #[arg(long, value_name = "BOOL")]
    pub(crate) clockwise: Option<bool>,
    /// Draw the categories from the right, the last one on the left
    #[arg(long, value_name = "BOOL")]
    pub(crate) reversed: Option<bool>,
    /// The chart's own title; pass an empty string to clear it
    #[arg(long, value_name = "TEXT")]
    pub(crate) title: Option<String>,
    /// Where the legend sits, or none
    #[arg(value_enum, long)]
    pub(crate) legend: Option<LegendArg>,
    /// The x axis' own title; pass an empty string to clear it
    #[arg(long, value_name = "TEXT")]
    pub(crate) x_axis_label: Option<String>,
    /// The y axis' own title; pass an empty string to clear it
    #[arg(long, value_name = "TEXT")]
    pub(crate) y_axis_label: Option<String>,
    /// Draw the category names along the x axis
    #[arg(long, value_name = "BOOL")]
    pub(crate) x_tick_labels: Option<bool>,
    /// Draw the value scale along the y axis
    #[arg(long, value_name = "BOOL")]
    pub(crate) y_tick_labels: Option<bool>,
    /// Rule gridlines up from the x axis
    #[arg(long, value_name = "BOOL")]
    pub(crate) x_gridlines: Option<bool>,
    /// Rule gridlines across from the y axis
    #[arg(long, value_name = "BOOL")]
    pub(crate) y_gridlines: Option<bool>,
    /// Start the y axis at this value; `auto` leaves it to the data
    #[arg(long, value_name = "NUMBER", value_parser = scale_end, allow_hyphen_values = true)]
    pub(crate) y_min: Option<ScaleEnd>,
    /// End the y axis at this value; `auto` leaves it to the data
    #[arg(long, value_name = "NUMBER", value_parser = scale_end, allow_hyphen_values = true)]
    pub(crate) y_max: Option<ScaleEnd>,
    /// Count the y axis in powers of ten
    #[arg(long, value_name = "BOOL")]
    pub(crate) y_log: Option<bool>,
}

#[derive(Args)]
pub(crate) struct ChartList {
    pub(crate) file: PathBuf,
    /// Defaults to the first
    pub(crate) sheet: Option<String>,
}

#[derive(Args)]
pub(crate) struct Inspect {
    pub(crate) file: PathBuf,
    /// A cell or a range: B2, B2:D9, A:C, 3:5 or Data.B2:D9
    #[arg(required_unless_present = "chart")]
    pub(crate) range: Option<String>,
    /// Inspect the chart at this position in `chart-list` instead, 0-based
    #[arg(long, conflicts_with = "range")]
    pub(crate) chart: Option<usize>,
    /// The chart's sheet; defaults to the first
    #[arg(long, requires = "chart")]
    pub(crate) sheet: Option<String>,
}

#[derive(Args)]
pub(crate) struct Dependencies {
    pub(crate) file: PathBuf,
    /// One cell: B2 or Data.B2
    pub(crate) cell: String,
    /// How many levels of each tree to list
    #[arg(long, default_value_t = 1)]
    pub(crate) depth: usize,
}

#[derive(Args)]
pub(crate) struct ChartRemove {
    pub(crate) file: PathBuf,
    /// The chart's position in `chart-list`, 0-based
    pub(crate) index: usize,
    /// Defaults to the first
    pub(crate) sheet: Option<String>,
}

#[derive(Args)]
pub(crate) struct ChartExport {
    pub(crate) file: PathBuf,
    /// The chart's position in `chart-list`, 0-based
    pub(crate) index: usize,
    /// Where to write it: a name ending in .svg or .png
    pub(crate) out: PathBuf,
    /// Defaults to the first
    #[arg(long)]
    pub(crate) sheet: Option<String>,
}

#[derive(Args)]
pub(crate) struct ChartReshape {
    pub(crate) file: PathBuf,
    /// The chart's position in `chart-list`, 0-based
    pub(crate) index: usize,
    #[arg(long)]
    pub(crate) x: String,
    #[arg(long)]
    pub(crate) y: String,
    #[arg(long)]
    pub(crate) width: String,
    #[arg(long)]
    pub(crate) height: String,
    /// Defaults to the first
    #[arg(long)]
    pub(crate) sheet: Option<String>,
}

#[derive(Args)]
pub(crate) struct ChartStyle {
    pub(crate) file: PathBuf,
    /// The chart's position in `chart-list`, 0-based
    pub(crate) index: usize,
    /// Defaults to the first
    #[arg(long)]
    pub(crate) sheet: Option<String>,
    /// The x axis' own title; pass an empty string to clear it
    #[arg(long, value_name = "TEXT")]
    pub(crate) x_axis_label: Option<String>,
    /// The y axis' own title; pass an empty string to clear it
    #[arg(long, value_name = "TEXT")]
    pub(crate) y_axis_label: Option<String>,
    /// Draw the category names along the x axis
    #[arg(long, value_name = "BOOL")]
    pub(crate) x_tick_labels: Option<bool>,
    /// Draw the value scale along the y axis
    #[arg(long, value_name = "BOOL")]
    pub(crate) y_tick_labels: Option<bool>,
    /// Rule gridlines up from the x axis
    #[arg(long, value_name = "BOOL")]
    pub(crate) x_gridlines: Option<bool>,
    /// Rule gridlines across from the y axis
    #[arg(long, value_name = "BOOL")]
    pub(crate) y_gridlines: Option<bool>,
    /// Start the y axis at this value; `auto` leaves it to the data
    #[arg(long, value_name = "NUMBER", value_parser = scale_end, allow_hyphen_values = true)]
    pub(crate) y_min: Option<ScaleEnd>,
    /// End the y axis at this value; `auto` leaves it to the data
    #[arg(long, value_name = "NUMBER", value_parser = scale_end, allow_hyphen_values = true)]
    pub(crate) y_max: Option<ScaleEnd>,
    /// Count the y axis in powers of ten
    #[arg(long, value_name = "BOOL")]
    pub(crate) y_log: Option<bool>,
    /// A bar or line series' whole colour, as `SERIES=COLOR` (a palette name or
    /// `#rrggbb`) — `SERIES=` clears it. Repeat for more than one series.
    #[arg(long = "series-color", value_name = "SERIES=COLOR")]
    pub(crate) series_color: Vec<String>,
    /// One bar's or slice's colour, as `SERIES.POINT=COLOR` — `SERIES.POINT=` clears it.
    /// Repeat for more than one.
    #[arg(long = "point-color", value_name = "SERIES.POINT=COLOR")]
    pub(crate) point_color: Vec<String>,
}
