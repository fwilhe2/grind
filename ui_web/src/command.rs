// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The command palette's vocabulary — every verb either pane can do, as data. **This shell's
//! answer to a menu bar**: a tab has none, and a pretend one makes a worse copy of a desktop
//! application. So the verbs are one searchable list Ctrl+K opens, the toolbar carries what a
//! pointer wants (toggles, swatches), and nothing is reachable from one and not the other.
//!
//! Data rather than closures: a [`Command`] is an `id` and some words, the pane matches on the id,
//! and the list tests on the host like the keymaps.
//!
//! The palette is also where **going somewhere** lives: a pane contributes [`Entry`] values for
//! whatever the query looks like — an address, a sheet, a heading — so the box that runs *Bold*
//! also jumps to `B12`.

use grind_core::said;

/// One verb, as the palette shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    /// What the pane matches on. Stable, lower-case, `group.verb` — never shown.
    pub id: &'static str,
    pub title: &'static str,
    pub group: &'static str,
    /// The shortcut, spelled for a reader. Empty when there is none, which is most of them:
    /// the palette *is* the shortcut.
    pub keys: &'static str,
    /// Whether it shows before anything has been typed. The list a reader meets should be
    /// short enough to read; everything else is one letter away.
    pub common: bool,
}

/// A row in the palette: a [`Command`], or something a pane made up for this query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub group: String,
    pub keys: String,
    /// Which characters of `title` the query matched, for the emphasis the palette draws.
    pub hits: Vec<usize>,
}

impl Entry {
    /// A pane's own entry — a place to go rather than a verb to run.
    pub fn target(id: impl Into<String>, title: impl Into<String>, group: &str) -> Self {
        Entry {
            id: id.into(),
            title: title.into(),
            group: said(group).to_owned(),
            keys: String::new(),
            hits: Vec::new(),
        }
    }
}

/// The spreadsheet's verbs. Each reaches an `App` method and is also on the toolbar or a key.
pub const SHEET: &[Command] = &[
    // --- what a document does ---
    cmd("doc.open", "Open document…", "Document", "Ctrl+O", true),
    // The welcome pane's two cards, reachable while a document is open too.
    cmd("doc.new-sheet", "New spreadsheet", "Document", "", false),
    cmd("doc.new-text", "New text document", "Document", "", false),
    cmd("doc.close", "Close document", "Document", "", false),
    cmd("doc.save", "Save", "Document", "Ctrl+S", true),
    cmd("doc.save-as", "Save as…", "Document", "", false),
    cmd("doc.download", "Download a copy", "Document", "", true),
    cmd("doc.rename", "Rename…", "Document", "", false),
    cmd("doc.guide", "User guide", "Document", "", false),
    cmd("doc.keys", "Keyboard shortcuts", "Document", "F1", false),
    cmd("doc.import-report", "Import report", "Document", "", false),
    cmd(
        "doc.properties",
        "Document properties",
        "Document",
        "",
        false,
    ),
    cmd("doc.preferences", "Preferences", "Document", "", false),
    cmd("doc.languages", "Languages…", "Document", "", false),
    cmd("doc.about", "About this build", "Document", "", false),
    cmd("doc.undo", "Undo", "Document", "Ctrl+Z", false),
    cmd("doc.redo", "Redo", "Document", "Ctrl+Shift+Z", false),
    // --- spelling (`doc/spelling.md`): a language for this kind of document, remembered ---
    // The status bar's picker opens the palette on these.
    // The personal dictionary: under the same `Spelling:` the picker opens the palette on.
    cmd(
        "spell.words",
        "Spelling: your dictionary…",
        "Spelling",
        "",
        false,
    ),
    cmd(
        "spell.add-word",
        "Spelling: add a word to your dictionary…",
        "Spelling",
        "",
        false,
    ),
    cmd(
        "spell.auto",
        "Spelling: all languages",
        "Spelling",
        "",
        false,
    ),
    cmd(
        "spell.en-US",
        "Spelling: English (US)",
        "Spelling",
        "",
        false,
    ),
    cmd("spell.de-DE", "Spelling: Deutsch", "Spelling", "", false),
    cmd("spell.fr-FR", "Spelling: Français", "Spelling", "", false),
    cmd("spell.es-ES", "Spelling: Español", "Spelling", "", false),
    cmd("spell.it-IT", "Spelling: Italiano", "Spelling", "", false),
    cmd("spell.pt-PT", "Spelling: Português", "Spelling", "", false),
    cmd("spell.pl-PL", "Spelling: Polski", "Spelling", "", false),
    cmd("spell.off", "Spelling: off", "Spelling", "", false),
    cmd(
        "spell.languages",
        "Spelling: Languages…",
        "Spelling",
        "",
        false,
    ),
    cmd(
        "spell.next",
        "Go to the next misspelling",
        "Spelling",
        "",
        false,
    ),
    cmd("sheet.recalc", "Recalculate", "Document", "F9", true),
    // The tape (`doc/calc.md`): a scratch calculator that opens as a sheet.
    cmd("sheet.tape", "Scratch calculator", "Document", "", false),
    // CSV, the one non-ODF format read and written (`doc/not-doing.md` §2). Two export rows, since
    // the delimiter comes from the name a download takes (`csv::Dialect::for_name`); importing
    // needs one, the delimiter being read from the content.
    cmd("doc.import-csv", "Import CSV…", "Document", "", false),
    cmd(
        "doc.import-csv-with",
        "Import CSV with options…",
        "Document",
        "",
        false,
    ),
    cmd("doc.export-csv", "Export as CSV", "Document", "", false),
    cmd("doc.export-tsv", "Export as TSV", "Document", "", false),
    // The page on paper (`doc/pdf-export.md`): the same typesetting downloaded, previewed, or
    // opened in the browser's own viewer to print from.
    cmd(
        "doc.export-pdf",
        "Export as PDF",
        "Document",
        "Ctrl+Shift+E",
        false,
    ),
    cmd("doc.print-preview", "Print preview", "Document", "", false),
    cmd(
        "doc.print-pdf",
        "Print (opens the PDF)",
        "Document",
        "Ctrl+P",
        false,
    ),
    // --- the selection ---
    cmd("edit.copy", "Copy", "Edit", "Ctrl+C", true),
    cmd("edit.cut", "Cut", "Edit", "Ctrl+X", false),
    cmd("edit.paste", "Paste", "Edit", "Ctrl+V", false),
    cmd("edit.clear", "Clear contents", "Edit", "Del", false),
    cmd("edit.fill-down", "Fill down", "Edit", "Ctrl+D", true),
    cmd("edit.fill-right", "Fill right", "Edit", "Ctrl+R", false),
    cmd(
        "edit.paste-transposed",
        "Paste transposed",
        "Edit",
        "",
        false,
    ),
    cmd("edit.paste-add", "Paste adding", "Edit", "", false),
    cmd(
        "edit.paste-subtract",
        "Paste subtracting",
        "Edit",
        "",
        false,
    ),
    cmd(
        "edit.paste-multiply",
        "Paste multiplying",
        "Edit",
        "",
        false,
    ),
    cmd("edit.paste-divide", "Paste dividing", "Edit", "", false),
    cmd(
        "edit.copy-total",
        "Copy the selection's total",
        "Edit",
        "",
        false,
    ),
    cmd("edit.insert-sum", "Insert sum below", "Edit", "", false),
    cmd("edit.insert-count", "Insert count below", "Edit", "", false),
    cmd(
        "edit.insert-average",
        "Insert average below",
        "Edit",
        "",
        false,
    ),
    cmd("edit.sort-ascending", "Sort ascending", "Edit", "", false),
    cmd("edit.sort-descending", "Sort descending", "Edit", "", false),
    cmd(
        "edit.insert-rows",
        "Insert rows above",
        "Edit",
        "Alt+Shift+↑",
        false,
    ),
    cmd(
        "edit.insert-rows-below",
        "Insert rows below",
        "Edit",
        "Alt+Shift+↓",
        false,
    ),
    cmd("edit.delete-rows", "Delete rows", "Edit", "", false),
    cmd(
        "edit.insert-cols",
        "Insert columns left",
        "Edit",
        "Alt+Shift+←",
        false,
    ),
    cmd(
        "edit.insert-cols-right",
        "Insert columns right",
        "Edit",
        "Alt+Shift+→",
        false,
    ),
    cmd("edit.delete-cols", "Delete columns", "Edit", "", false),
    cmd("edit.merge", "Merge cells", "Edit", "", false),
    cmd("edit.unmerge", "Unmerge cells", "Edit", "", false),
    cmd(
        "edit.select-all",
        "Select the whole sheet",
        "Edit",
        "Ctrl+A",
        false,
    ),
    // Finding is the palette itself — type a word and the cells holding it are listed after
    // the verbs — so these are the two steps after that and the one verb that writes.
    cmd("edit.find-next", "Find next", "Edit", "F3", false),
    cmd(
        "edit.find-previous",
        "Find previous",
        "Edit",
        "Shift+F3",
        false,
    ),
    cmd(
        "edit.replace",
        "Replace in every cell…",
        "Edit",
        "Ctrl+H",
        false,
    ),
    // --- how it looks ---
    cmd("style.bold", "Bold", "Format", "Ctrl+B", true),
    cmd("style.italic", "Italic", "Format", "Ctrl+I", true),
    cmd("style.underline", "Underline", "Format", "Ctrl+U", true),
    cmd("style.strike", "Strikethrough", "Format", "", false),
    cmd("style.align-left", "Align left", "Format", "", false),
    cmd("style.align-center", "Align centre", "Format", "", false),
    cmd("style.align-right", "Align right", "Format", "", false),
    // Whole indent levels, `format::indented`'s — the step an imported workbook's indents use.
    cmd("style.indent-less", "Decrease indent", "Format", "", false),
    cmd("style.indent-more", "Increase indent", "Format", "", false),
    // `format::ROTATIONS`, in the same order.
    cmd("style.rotate-0", "No rotation", "Format", "", false),
    cmd(
        "style.rotate-1",
        "Angle counterclockwise",
        "Format",
        "",
        false,
    ),
    cmd("style.rotate-2", "Angle clockwise", "Format", "", false),
    cmd("style.rotate-3", "Rotate text up", "Format", "", false),
    cmd("style.rotate-4", "Rotate text down", "Format", "", false),
    cmd(
        "style.align-clear",
        "Align automatically",
        "Format",
        "",
        false,
    ),
    cmd("style.wrap", "Wrap text", "Format", "", false),
    cmd("style.border", "Add borders", "Format", "", false),
    cmd("style.border-clear", "Remove borders", "Format", "", false),
    cmd("style.clear", "Clear formatting", "Format", "", true),
    // --- what it means ---
    cmd("format.general", "Number: general", "Number", "", true),
    cmd("format.number", "Number: 1 234.57", "Number", "", false),
    cmd("format.integer", "Number: 1 235", "Number", "", false),
    cmd("format.percent", "Number: per cent", "Number", "", false),
    cmd(
        "format.currency",
        "Number: currency, euro (€)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-$",
        "Number: currency, US dollar ($)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-£",
        "Number: currency, pound sterling (£)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-AUD",
        "Number: currency, Australian dollar (AUD)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-BRL",
        "Number: currency, Brazilian real (BRL)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-CAD",
        "Number: currency, Canadian dollar (CAD)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-CLP",
        "Number: currency, Chilean peso (CLP)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-CNY",
        "Number: currency, Chinese yuan (CNY)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-COP",
        "Number: currency, Colombian peso (COP)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-CZK",
        "Number: currency, Czech koruna (CZK)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-DKK",
        "Number: currency, Danish krone (DKK)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-EGP",
        "Number: currency, Egyptian pound (EGP)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-HKD",
        "Number: currency, Hong Kong dollar (HKD)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-HUF",
        "Number: currency, Hungarian forint (HUF)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-ISK",
        "Number: currency, Icelandic króna (ISK)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-INR",
        "Number: currency, Indian rupee (INR)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-IDR",
        "Number: currency, Indonesian rupiah (IDR)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-ILS",
        "Number: currency, Israeli new shekel (ILS)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-¥",
        "Number: currency, Japanese yen (¥)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-MYR",
        "Number: currency, Malaysian ringgit (MYR)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-MXN",
        "Number: currency, Mexican peso (MXN)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-NZD",
        "Number: currency, New Zealand dollar (NZD)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-NGN",
        "Number: currency, Nigerian naira (NGN)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-NOK",
        "Number: currency, Norwegian krone (NOK)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-PHP",
        "Number: currency, Philippine peso (PHP)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-PLN",
        "Number: currency, Polish złoty (PLN)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-RON",
        "Number: currency, Romanian leu (RON)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-SAR",
        "Number: currency, Saudi riyal (SAR)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-SGD",
        "Number: currency, Singapore dollar (SGD)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-ZAR",
        "Number: currency, South African rand (ZAR)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-KRW",
        "Number: currency, South Korean won (KRW)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-SEK",
        "Number: currency, Swedish krona (SEK)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-CHF",
        "Number: currency, Swiss franc (CHF)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-TWD",
        "Number: currency, Taiwan dollar (TWD)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-THB",
        "Number: currency, Thai baht (THB)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-TRY",
        "Number: currency, Turkish lira (TRY)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-AED",
        "Number: currency, UAE dirham (AED)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-UAH",
        "Number: currency, Ukrainian hryvnia (UAH)",
        "Number",
        "",
        false,
    ),
    cmd(
        "format.currency-VND",
        "Number: currency, Vietnamese dong (VND)",
        "Number",
        "",
        false,
    ),
    cmd("format.date", "Number: date", "Number", "", false),
    cmd(
        "format.datetime",
        "Number: date and time",
        "Number",
        "",
        false,
    ),
    cmd("format.time", "Number: time", "Number", "", false),
    cmd(
        "format.duration",
        "Number: duration, past 24 hours",
        "Number",
        "",
        false,
    ),
    cmd("format.fraction", "Number: fraction", "Number", "", false),
    cmd("format.more", "More decimal places", "Number", "", false),
    cmd("format.fewer", "Fewer decimal places", "Number", "", false),
    cmd(
        "format.grouping",
        "Group thousands (on or off)",
        "Number",
        "",
        false,
    ),
    // --- what it is, rather than what it says ---
    //
    // `doc/view-modes.md`'s readings: neither writes anything, and the same command turns one off.
    cmd("view.roles", "Show what each cell is", "View", "", true),
    cmd("view.names", "Show where names live", "View", "", false),
    cmd(
        "view.findings",
        "Mark cells with findings",
        "View",
        "Shift+F8",
        false,
    ),
    cmd(
        "view.formulas",
        "Show formulas instead of results",
        "View",
        "",
        false,
    ),
    // The plain-words reading beside the formula bar at rest (`assist::friendly_line`), on by
    // default as in the GNOME and Windows windows; the bar itself keeps the stored text, since
    // it is an input somebody may type in.
    cmd(
        "view.friendly",
        "Read formulas in plain words",
        "View",
        "",
        false,
    ),
    cmd("view.zoom-in", "Zoom in", "View", "", false),
    cmd("view.zoom-out", "Zoom out", "View", "", false),
    cmd("view.zoom-reset", "Zoom to 100%", "View", "", false),
    // `doc/dsl.md` §6. The same command turns it off, like the two above, and for the same
    // reason: it is a *reading* of the document and writes nothing.
    cmd("view.source", "Show the source", "View", "", false),
    // What the document says about itself; the same word closes it, like the readings above.
    cmd("view.problems", "Check the document", "View", "", false),
    // Every formula in the document, filtered by a word, in the problems pane's shape.
    cmd(
        "sheet.calculations",
        "Find a calculation…",
        "View",
        "",
        false,
    ),
    // What the active cell reads and what reads it, in the same pane, and marked on the grid
    // while its cells are visited; asked again while it shows, it goes.
    cmd(
        "sheet.dependencies",
        "Trace dependencies",
        "View",
        "",
        false,
    ),
    // --- the workbook ---
    cmd("sheet.add", "Add a sheet", "Sheets", "", true),
    cmd("sheet.rename", "Rename this sheet…", "Sheets", "", false),
    cmd("sheet.delete", "Delete this sheet", "Sheets", "", false),
    cmd("sheet.hide", "Hide this sheet", "Sheets", "", false),
    cmd("sheet.show", "Show a hidden sheet…", "Sheets", "", false),
    // At the active cell, as LibreOffice's; on a sheet with a freeze, the same command lifts it.
    cmd("sheet.freeze", "Freeze rows and columns", "View", "", false),
    cmd("sheet.freeze-row", "Freeze row 1", "View", "", false),
    cmd(
        "sheet.reread",
        "Make the last entry a date or a number",
        "Data",
        "",
        false,
    ),
    cmd(
        "sheet.print-range",
        "Print only the selection, or the whole sheet again",
        "Document",
        "",
        false,
    ),
    cmd(
        "sheet.print-repeat",
        "Repeat rows or columns on every printed page",
        "Document",
        "",
        false,
    ),
    cmd(
        "sheet.error-cause",
        "Go to the error's cause",
        "View",
        "",
        false,
    ),
    // §5.4, the CLI's `sheet hide`/`--unhide` reached from here: hide or show the rows or
    // columns the selection spans.
    cmd("sheet.hide-rows", "Hide rows", "Sheets", "", false),
    cmd("sheet.unhide-rows", "Unhide rows", "Sheets", "", false),
    cmd("sheet.hide-cols", "Hide columns", "Sheets", "", false),
    cmd("sheet.unhide-cols", "Unhide columns", "Sheets", "", false),
    // A length asked for in a prompt, over every selected row or column in one undo step — the
    // browser has no edge to drag.
    cmd("sheet.row-height", "Row height…", "Sheets", "", false),
    cmd("sheet.col-width", "Column width…", "Sheets", "", false),
    cmd(
        "sheet.fit-cols",
        "Fit column width to text",
        "Sheets",
        "",
        false,
    ),
    cmd(
        "sheet.fit-rows",
        "Fit row height to content",
        "Sheets",
        "",
        false,
    ),
    // The GNOME window's verb of the same name: every column in use and every row, one undo step.
    cmd("sheet.fit-all", "Fit content to cells", "Sheets", "", false),
    // Fit on open: every document fitted as it opens, on screen only, until its sizes are kept.
    cmd(
        "sheet.fit-on-open",
        "Fit on open (turn on or off)",
        "Sheets",
        "",
        false,
    ),
    cmd("sheet.keep-fit", "Keep these sizes", "Sheets", "", false),
    cmd(
        "sheet.comment",
        "Comment on this cell…",
        "Sheets",
        "",
        false,
    ),
    cmd("sheet.choose", "Choose from list", "Sheets", "Alt+↓", false),
    cmd(
        "sheet.today",
        "Insert today's date",
        "Sheets",
        "Ctrl+;",
        false,
    ),
    cmd("sheet.pick-date", "Pick a date…", "Sheets", "", false),
    cmd("sheet.accept", "Accepted entries…", "Sheets", "", false),
    cmd("sheet.link", "Link this cell…", "Sheets", "", false),
    cmd("sheet.follow-link", "Open link", "Sheets", "", false),
    // §6.5: a name for the selection, and the three things done to one that carries every use.
    cmd(
        "name.define",
        "Define a name for the selection…",
        "Names",
        "",
        false,
    ),
    cmd("name.rename", "Rename a name…", "Names", "", false),
    cmd(
        "name.inline",
        "Inline a name into its uses…",
        "Names",
        "",
        false,
    ),
    cmd("name.delete", "Delete a name…", "Names", "", false),
    cmd("edit.evaluate", "Evaluate a formula…", "Edit", "", false),
    cmd(
        "edit.explain",
        "Explain this formula in words",
        "Edit",
        "",
        false,
    ),
    // Charts: authored beside the table the selection means (`verbs::insert_chart`) and changed in
    // words (`verbs::restyle_chart`). The last three mean the selected chart — a click on one
    // selects it (`sheet/grab.rs`) — else the sheet's last.
    cmd(
        "chart.preview",
        "Preview the chart for the selection…",
        "Charts",
        "",
        false,
    ),
    cmd(
        "chart.insert",
        "Insert a chart from the selection",
        "Charts",
        "",
        false,
    ),
    // The kinds, as GNOME's dialog offers them: inserted as one (`verbs::insert_chart`'s
    // `kind`) or the chart turned into one (`verbs::set_chart_kind`).
    cmd(
        "chart.insert-bar",
        "Insert a bar chart from the selection",
        "Charts",
        "",
        false,
    ),
    cmd(
        "chart.insert-line",
        "Insert a line chart from the selection",
        "Charts",
        "",
        false,
    ),
    cmd(
        "chart.insert-pie",
        "Insert a pie chart from the selection",
        "Charts",
        "",
        false,
    ),
    cmd(
        "chart.insert-area",
        "Insert an area chart from the selection",
        "Charts",
        "",
        false,
    ),
    cmd(
        "chart.kind-bar",
        "Make the chart a bar chart",
        "Charts",
        "",
        false,
    ),
    cmd(
        "chart.kind-line",
        "Make the chart a line chart",
        "Charts",
        "",
        false,
    ),
    cmd(
        "chart.kind-pie",
        "Make the chart a pie chart",
        "Charts",
        "",
        false,
    ),
    cmd(
        "chart.kind-area",
        "Make the chart an area chart",
        "Charts",
        "",
        false,
    ),
    cmd("chart.restyle", "Change the chart…", "Charts", "", false),
    cmd("chart.move", "Move the chart here", "Charts", "", false),
    cmd(
        "chart.save-png",
        "Save the chart as a PNG picture",
        "Charts",
        "",
        false,
    ),
    cmd(
        "chart.save-svg",
        "Save the chart as an SVG drawing",
        "Charts",
        "",
        false,
    ),
    cmd("chart.delete", "Delete the chart", "Charts", "", false),
    cmd("doc.locale", "Document locale…", "Document", "", false),
    cmd(
        "doc.normalize-locale",
        "Normalize number locale",
        "Document",
        "",
        false,
    ),
    cmd(
        "edit.fill-across",
        "Fill the selection from its first cell",
        "Edit",
        "",
        false,
    ),
    cmd(
        "edit.copy-value",
        "Copy as shown (values, not formulas)",
        "Edit",
        "",
        false,
    ),
    cmd("edit.copy-format", "Copy formatting", "Edit", "", false),
    cmd("edit.paste-format", "Paste formatting", "Edit", "", false),
    cmd(
        "edit.formula-to-value",
        "Replace formulas with their values",
        "Edit",
        "",
        false,
    ),
    // §9.4: filter the selection, or clear the filter the sheet already has. The same key
    // both LibreOffice Calc and Excel use.
    cmd(
        "sheet.filter",
        "Filter rows",
        "Sheets",
        "Ctrl+Shift+L",
        false,
    ),
    // §9.4's filter plus alternating row shading, an optional totals row and a name, one
    // undo step — `App::format_table`. No dialog: like `sheet.filter`, the selection *is*
    // the range, its first row is the heading, and the name auto-generates.
    cmd("sheet.format-table", "Format as table", "Sheets", "", false),
    cmd("bar.edit", "Data bars…", "Rules", "", false),
    // Conditional formatting (`doc/conditional-format.md` §4): a rule over the selection, asked
    // for in two prompts — the condition, then the look — and taken away by number or by the
    // range it touches. What a look writes is `grind_sheet::rule::Look`'s, as in every shell.
    cmd(
        "rule.add",
        "Conditional format for the selection…",
        "Rules",
        "",
        false,
    ),
    cmd(
        "rule.remove",
        "Remove a conditional format…",
        "Rules",
        "",
        false,
    ),
    cmd(
        "rule.clear",
        "Remove conditional formats from the selection",
        "Rules",
        "",
        false,
    ),
    // The same composite with a totals row, whose aggregate it asks for — a second row rather
    // than a prompt on the first, so the plain one stays zero-prompt (`Ui::format_table`).
    cmd(
        "sheet.format-table-totals",
        "Format as table with totals…",
        "Sheets",
        "",
        false,
    ),
];

/// The verbs about paper, which a Markdown document has none of.
pub const FOR_PAPER: [&str; 2] = ["doc.page-setup", "doc.print-preview"];

/// The word processor's verbs.
pub const TEXT: &[Command] = &[
    cmd("doc.open", "Open document…", "Document", "Ctrl+O", true),
    cmd("doc.new-sheet", "New spreadsheet", "Document", "", false),
    cmd("doc.new-text", "New text document", "Document", "", false),
    cmd("doc.close", "Close document", "Document", "", false),
    cmd("doc.save", "Save", "Document", "Ctrl+S", true),
    cmd("doc.save-as", "Save as…", "Document", "", false),
    cmd("doc.download", "Download a copy", "Document", "", true),
    cmd("doc.rename", "Rename…", "Document", "", false),
    cmd("doc.guide", "User guide", "Document", "", false),
    cmd("doc.keys", "Keyboard shortcuts", "Document", "F1", false),
    cmd("doc.import-report", "Import report", "Document", "", false),
    cmd(
        "doc.properties",
        "Document properties",
        "Document",
        "",
        false,
    ),
    cmd("doc.preferences", "Preferences", "Document", "", false),
    cmd("doc.languages", "Languages…", "Document", "", false),
    cmd("doc.about", "About this build", "Document", "", false),
    cmd("doc.undo", "Undo", "Document", "Ctrl+Z", false),
    cmd("doc.redo", "Redo", "Document", "Ctrl+Shift+Z", false),
    // --- spelling (`doc/spelling.md`): a language for this kind of document, remembered ---
    // The status bar's picker opens the palette on these.
    // The personal dictionary: under the same `Spelling:` the picker opens the palette on.
    cmd(
        "spell.words",
        "Spelling: your dictionary…",
        "Spelling",
        "",
        false,
    ),
    cmd(
        "spell.add-word",
        "Spelling: add a word to your dictionary…",
        "Spelling",
        "",
        false,
    ),
    cmd(
        "spell.auto",
        "Spelling: all languages",
        "Spelling",
        "",
        false,
    ),
    cmd(
        "spell.en-US",
        "Spelling: English (US)",
        "Spelling",
        "",
        false,
    ),
    cmd("spell.de-DE", "Spelling: Deutsch", "Spelling", "", false),
    cmd("spell.fr-FR", "Spelling: Français", "Spelling", "", false),
    cmd("spell.es-ES", "Spelling: Español", "Spelling", "", false),
    cmd("spell.it-IT", "Spelling: Italiano", "Spelling", "", false),
    cmd("spell.pt-PT", "Spelling: Português", "Spelling", "", false),
    cmd("spell.pl-PL", "Spelling: Polski", "Spelling", "", false),
    cmd("spell.off", "Spelling: off", "Spelling", "", false),
    cmd(
        "spell.languages",
        "Spelling: Languages…",
        "Spelling",
        "",
        false,
    ),
    cmd(
        "spell.next",
        "Go to the next misspelling",
        "Spelling",
        "",
        false,
    ),
    // --- grammar (`doc/grammar.md`): the built-in checker, remembered for this browser ---
    cmd(
        "grammar.next",
        "Go to the next grammar finding",
        "Grammar",
        "",
        false,
    ),
    cmd("grammar.on", "Grammar: check", "Grammar", "", false),
    cmd("grammar.off", "Grammar: off", "Grammar", "", false),
    cmd(
        "grammar.style-on",
        "Grammar: style suggestions too",
        "Grammar",
        "",
        false,
    ),
    cmd(
        "grammar.style-off",
        "Grammar: no style suggestions",
        "Grammar",
        "",
        false,
    ),
    // Markdown, the word processor's CSV: read in before the caret's block, written out from the
    // selection (or the whole document). A download names itself, so no dialect to choose.
    cmd(
        "doc.import-markdown",
        "Import Markdown…",
        "Document",
        "",
        false,
    ),
    cmd(
        "doc.export-markdown",
        "Export as Markdown",
        "Document",
        "",
        false,
    ),
    // The page on paper (`doc/pdf-export.md`): the same typesetting downloaded, previewed, or
    // opened in the browser's own viewer to print from.
    cmd(
        "doc.export-pdf",
        "Export as PDF",
        "Document",
        "Ctrl+Shift+E",
        false,
    ),
    cmd("doc.print-preview", "Print preview", "Document", "", false),
    cmd(
        "doc.print-pdf",
        "Print (opens the PDF)",
        "Document",
        "Ctrl+P",
        false,
    ),
    cmd("doc.page-setup", "Page setup…", "Document", "", false),
    cmd("edit.copy", "Copy", "Edit", "Ctrl+C", true),
    cmd("edit.cut", "Cut", "Edit", "Ctrl+X", false),
    cmd("edit.paste", "Paste", "Edit", "Ctrl+V", false),
    cmd(
        "edit.select-all",
        "Select everything",
        "Edit",
        "Ctrl+A",
        false,
    ),
    // Finding is the palette itself, as over a spreadsheet: type a word and the places that hold
    // it are listed after the verbs (`text::Ui::found`) — so these are the two steps after that
    // and the one verb that writes.
    cmd("edit.find-next", "Find next", "Edit", "F3", false),
    cmd(
        "edit.find-previous",
        "Find previous",
        "Edit",
        "Shift+F3",
        false,
    ),
    cmd(
        "edit.replace",
        "Replace in the document…",
        "Edit",
        "Ctrl+H",
        false,
    ),
    cmd("char.bold", "Bold", "Format", "Ctrl+B", true),
    cmd("char.italic", "Italic", "Format", "Ctrl+I", true),
    cmd("char.underline", "Underline", "Format", "Ctrl+U", true),
    cmd("char.strike", "Strikethrough", "Format", "", false),
    cmd("char.code", "Monospace", "Format", "", false),
    cmd("char.family", "Font family…", "Format", "", false),
    cmd("char.size", "Font size…", "Format", "", false),
    cmd("char.clear", "Clear formatting", "Format", "", true),
    cmd("char.link", "Link…", "Format", "", false),
    cmd("char.unlink", "Remove the link", "Format", "", false),
    cmd("block.body", "Body text", "Structure", "Ctrl+0", true),
    cmd("block.h1", "Heading 1", "Structure", "Ctrl+1", true),
    cmd("block.h2", "Heading 2", "Structure", "Ctrl+2", true),
    cmd("block.h3", "Heading 3", "Structure", "Ctrl+3", false),
    cmd("block.h4", "Heading 4", "Structure", "", false),
    cmd("block.h5", "Heading 5", "Structure", "", false),
    cmd("block.h6", "Heading 6", "Structure", "", false),
    cmd("block.title", "Title", "Structure", "", false),
    cmd("block.subtitle", "Subtitle", "Structure", "", false),
    cmd("block.list", "Bulleted list", "Structure", "", false),
    cmd("block.numbers", "Numbered list", "Structure", "", false),
    cmd(
        "block.indent",
        "Indent this list item",
        "Structure",
        "Tab",
        false,
    ),
    cmd(
        "block.outdent",
        "Outdent this list item",
        "Structure",
        "Shift+Tab",
        false,
    ),
    cmd("block.up", "Move paragraph up", "Structure", "", false),
    cmd("block.down", "Move paragraph down", "Structure", "", false),
    cmd("section.up", "Move section up", "Structure", "", false),
    cmd("section.down", "Move section down", "Structure", "", false),
    cmd("block.delete", "Delete paragraph", "Structure", "", false),
    cmd("block.table", "Insert a table…", "Structure", "", false),
    cmd(
        "block.header-row",
        "Repeat the table's header row, or not",
        "Structure",
        "",
        false,
    ),
    cmd(
        "block.equal-columns",
        "Make the table's columns equally wide",
        "Structure",
        "",
        false,
    ),
    cmd(
        "block.merge-cells",
        "Merge the selected cells",
        "Structure",
        "",
        false,
    ),
    cmd(
        "block.unmerge-cells",
        "Unmerge the cells here",
        "Structure",
        "",
        false,
    ),
    cmd(
        "block.insert-rows",
        "Insert table rows above",
        "Structure",
        "",
        false,
    ),
    cmd(
        "block.insert-rows-below",
        "Insert table rows below",
        "Structure",
        "",
        false,
    ),
    cmd(
        "block.insert-cols",
        "Insert table columns left",
        "Structure",
        "",
        false,
    ),
    cmd(
        "block.insert-cols-right",
        "Insert table columns right",
        "Structure",
        "",
        false,
    ),
    cmd(
        "block.delete-rows",
        "Delete table rows",
        "Structure",
        "",
        false,
    ),
    cmd(
        "block.delete-cols",
        "Delete table columns",
        "Structure",
        "",
        false,
    ),
    cmd("block.picture", "Insert a picture…", "Structure", "", false),
    cmd(
        "block.footnote",
        "Insert a footnote…",
        "Structure",
        "",
        false,
    ),
    cmd(
        "block.endnote",
        "Insert an endnote…",
        "Structure",
        "",
        false,
    ),
    cmd("block.note", "Edit the note…", "Structure", "", false),
    cmd(
        "block.alt",
        "Alt text for the picture…",
        "Structure",
        "",
        false,
    ),
    cmd(
        "block.replace-picture",
        "Replace the picture…",
        "Structure",
        "",
        false,
    ),
    cmd(
        "block.bookmark",
        "Bookmark this paragraph…",
        "Structure",
        "",
        false,
    ),
    cmd(
        "block.style",
        "Name this paragraph's style…",
        "Structure",
        "",
        false,
    ),
    // §3.6, the word processor's half of inline names: a bookmark is the one part of a text
    // document a reader cannot see at all, because it contributes no characters.
    cmd("view.names", "Show where bookmarks are", "View", "", false),
    cmd("view.source", "Show the source", "View", "", false),
    cmd("view.problems", "Check the document", "View", "", false),
    cmd("view.focus", "Focus mode", "View", "", false),
];

/// The welcome pane's verbs — what Ctrl+K offers when **no document is open**: the three cards the
/// pane draws. Bold or Recalculate over nothing would be verbs that cannot run.
pub const WELCOME: &[Command] = &[
    cmd("doc.new-sheet", "New spreadsheet", "Start", "", true),
    cmd("doc.new-text", "New text document", "Start", "", true),
    cmd("doc.open", "Open document…", "Start", "Ctrl+O", true),
];

/// What `grind serve` adds over a document that lives on it (`server.rs`). With no server these
/// are not in the palette at all.
pub const SERVER_LINKED: &[Command] = &[
    cmd("server.link", "Copy link", "Server", "", false),
    cmd(
        "server.delete",
        "Delete from the server…",
        "Server",
        "",
        false,
    ),
];

/// While its library is on screen.
pub const SERVER_LIBRARY: &[Command] = &[
    cmd(
        "server.search",
        "Search every document",
        "Server",
        "",
        false,
    ),
    cmd("server.check", "Check every document", "Server", "", false),
];

/// And when the server keeps its history.
pub const SERVER_HISTORY: &[Command] = &[cmd(
    "server.history",
    "Earlier versions…",
    "Server",
    "",
    false,
)];

/// `const fn` so the tables above stay readable — a struct literal per row is the same
/// information three times as tall.
/// The title and the group are in English, for [`said`].
const fn cmd(
    id: &'static str,
    title: &'static str,
    group: &'static str,
    keys: &'static str,
    common: bool,
) -> Command {
    Command {
        id,
        title,
        group,
        keys,
        common,
    }
}

/// The commands matching `needle`, best first — or, for an empty query, the common ones in
/// declared order. The rank is simple and **stable**: a first row that moves as a fourth letter is
/// typed is one nobody trusts to press Enter on.
#[must_use]
pub fn filter(commands: &[Command], needle: &str) -> Vec<Entry> {
    let needle = needle.trim();
    if needle.is_empty() {
        return commands
            .iter()
            .filter(|command| command.common)
            .map(|command| entry(command, Vec::new()))
            .collect();
    }
    let mut scored: Vec<(i32, usize, Entry)> = commands
        .iter()
        .enumerate()
        .filter_map(|(order, command)| {
            // The group is searchable too, so "number" finds every number format even though
            // none of their titles start with it.
            let haystack = format!("{} {}", said(command.title), said(command.group));
            let (score, hits) = score(&haystack, needle)?;
            // Only the hits inside the title can be drawn; the group's are off the end.
            let hits = hits
                .into_iter()
                .filter(|at| *at < said(command.title).chars().count())
                .collect();
            Some((score, order, entry(command, hits)))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, entry)| entry).collect()
}

/// [`filter`], with the commands run `lately` leading an empty query, newest first, whether or
/// not they are common ones.
#[must_use]
pub fn filter_lately(commands: &[Command], needle: &str, lately: &Lately) -> Vec<Entry> {
    let found = filter(commands, needle);
    if !needle.trim().is_empty() {
        return found;
    }
    let mut first: Vec<Entry> = lately
        .ids()
        .iter()
        .filter_map(|id| commands.iter().find(|command| command.id == id))
        .map(|command| entry(command, Vec::new()))
        .collect();
    let rest: Vec<Entry> = found
        .into_iter()
        .filter(|entry| !first.iter().any(|lead| lead.id == entry.id))
        .collect();
    first.extend(rest);
    first
}

fn entry(command: &Command, hits: Vec<usize>) -> Entry {
    Entry {
        id: command.id.to_owned(),
        title: said(command.title).to_owned(),
        group: said(command.group).to_owned(),
        keys: grind_core::said_keys(command.keys),
        hits,
    }
}

use grind_core::search::Lately;
/// How well `needle` matches `haystack`, and where — the core's, shared with the GTK window's
/// palette.
pub use grind_core::search::score;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_ran_lately_leads_an_empty_query_common_or_not() {
        let mut lately = Lately::default();
        lately.ran("sheet.recalc");
        lately.ran("text.only-elsewhere");
        let rare = SHEET.iter().find(|command| !command.common).unwrap();
        lately.ran(rare.id);
        let shown = filter_lately(SHEET, "", &lately);
        assert_eq!(shown[0].id, rare.id);
        assert_eq!(shown[1].id, "sheet.recalc");
        assert_eq!(shown.iter().filter(|e| e.id == "sheet.recalc").count(), 1);
        assert_eq!(filter_lately(SHEET, "bold", &lately), filter(SHEET, "bold"));
    }

    #[test]
    fn an_empty_query_shows_the_common_commands_in_order() {
        let shown = filter(SHEET, "");
        assert!(!shown.is_empty(), "an empty query shows nothing");
        assert!(shown.iter().all(|entry| entry.hits.is_empty()));
        // Declaration order, not alphabetical: the first thing offered is opening a document.
        assert_eq!(shown[0].id, "doc.open");
        let common = SHEET.iter().filter(|c| c.common).count();
        assert_eq!(shown.len(), common);
    }

    /// Both panes offer exactly the settings the other clients' menus do — `Setting::ALL`, each
    /// by its own name — so a language added to `grind-spell` is a row here or this fails.
    #[test]
    fn both_panes_offer_every_spelling_setting_by_name() {
        for table in [SHEET, TEXT] {
            for setting in grind_spell::Setting::ALL {
                let id = format!("spell.{}", setting.tag());
                let command = table
                    .iter()
                    .find(|command| command.id == id)
                    .unwrap_or_else(|| panic!("{id}"));
                let name = match setting {
                    grind_spell::Setting::In(_) => setting.label().to_owned(),
                    other => other.label().to_lowercase(),
                };
                assert_eq!(command.title, format!("Spelling: {name}"), "{id}");
            }
        }
        assert!(TEXT.iter().any(|c| c.id == "spell.next"));
        assert!(SHEET.iter().any(|c| c.id == "spell.next"));
    }

    #[test]
    fn a_query_searches_everything_including_the_uncommon() {
        let shown = filter(SHEET, "border");
        let ids: Vec<&str> = shown.iter().map(|e| e.id.as_str()).collect();
        assert!(ids.contains(&"style.border"), "{ids:?}");
        assert!(ids.contains(&"style.border-clear"), "{ids:?}");
    }

    /// The group is part of the haystack, so a word that appears in no title still finds the
    /// family it names.
    #[test]
    fn searching_by_group_finds_the_whole_group() {
        let ids: Vec<String> = filter(SHEET, "number").into_iter().map(|e| e.id).collect();
        assert!(ids.iter().any(|id| id == "format.percent"), "{ids:?}");
        assert!(ids.iter().any(|id| id == "format.date"), "{ids:?}");
    }

    #[test]
    fn the_exact_word_comes_first() {
        assert_eq!(filter(SHEET, "bold")[0].id, "style.bold");
        assert_eq!(filter(SHEET, "paste")[0].id, "edit.paste");
        assert_eq!(filter(TEXT, "heading 2")[0].id, "block.h2");
    }

    /// Every kind GNOME's chart dialog offers is a verb here too, to insert and to change to.
    #[test]
    fn every_chart_kind_is_a_verb_to_insert_and_to_change_to() {
        for kind in grind_sheet::ChartKind::ALL {
            let name = kind.name().to_lowercase();
            for id in [format!("chart.insert-{name}"), format!("chart.kind-{name}")] {
                assert!(SHEET.iter().any(|command| command.id == id), "{id}");
            }
            assert!(
                filter(SHEET, &format!("{name} chart"))
                    .iter()
                    .any(|e| e.id == format!("chart.insert-{name}")),
                "{name}"
            );
        }
    }

    #[test]
    fn a_letter_that_is_not_there_matches_nothing() {
        assert!(
            filter(SHEET, "zzzz").is_empty(),
            "{:?}",
            filter(SHEET, "zzzz")
        );
    }

    /// Markdown is blocks in both directions, so both rows are the page's alone.
    #[test]
    fn the_markdown_verbs_are_the_pages_alone_and_findable_by_name() {
        for id in ["doc.import-markdown", "doc.export-markdown"] {
            assert!(TEXT.iter().any(|command| command.id == id), "{id}");
            assert!(!SHEET.iter().any(|command| command.id == id), "{id}");
        }
        assert!(
            filter(TEXT, "markdown")
                .iter()
                .any(|entry| entry.id == "doc.export-markdown")
        );
    }

    /// Either document goes on paper, and each verb is findable by the word somebody would type
    /// (`doc/pdf-export.md`).
    #[test]
    fn the_pdf_verbs_are_both_panes_and_findable_by_name() {
        for table in [SHEET, TEXT] {
            for (word, id) in [("pdf", "doc.export-pdf"), ("print", "doc.print-preview")] {
                assert!(
                    filter(table, word).iter().any(|entry| entry.id == id),
                    "{id}"
                );
            }
        }
    }

    /// CSV is cells in both directions, so all three rows are the grid's — and each is findable
    /// by the word somebody would type, which is this shell's whole answer to having no menu
    /// bar to put them in.
    #[test]
    fn the_csv_verbs_are_the_grids_alone_and_findable_by_name() {
        for id in [
            "doc.import-csv",
            "doc.import-csv-with",
            "doc.export-csv",
            "doc.export-tsv",
        ] {
            assert!(SHEET.iter().any(|command| command.id == id), "{id}");
            assert!(
                !TEXT.iter().any(|command| command.id == id),
                "{id} is offered over a text document, which has no cells"
            );
        }
        let found: Vec<String> = filter(SHEET, "csv").into_iter().map(|e| e.id).collect();
        assert!(found.iter().any(|id| id == "doc.import-csv"), "{found:?}");
        assert!(found.iter().any(|id| id == "doc.export-csv"), "{found:?}");
        assert!(
            filter(SHEET, "tsv")
                .iter()
                .any(|entry| entry.id == "doc.export-tsv")
        );
    }

    /// The ranking itself is `grind_core::search`'s and tested there; what is this crate's is
    /// the slicing that follows — a hit past the end of the title would panic the palette.
    #[test]
    fn a_hit_in_the_group_is_dropped_before_the_title_is_sliced() {
        let entry = filter(SHEET, "format")
            .into_iter()
            .find(|e| e.id == "style.bold");
        if let Some(entry) = entry {
            assert!(
                entry
                    .hits
                    .iter()
                    .all(|at| *at < entry.title.chars().count())
            );
        }
    }

    /// The welcome pane offers exactly the three things a page with no document can do, each
    /// `Shell::run`'s own id, so a row here and the card in `index.html` mean the same.
    #[test]
    fn the_welcome_table_is_the_three_ways_to_get_a_document() {
        let ids: Vec<&str> = WELCOME.iter().map(|c| c.id).collect();
        assert_eq!(ids, vec!["doc.new-sheet", "doc.new-text", "doc.open"]);
        // All common: with three of them, an empty query showing fewer than all three would be
        // a list hiding a third of itself for no reason.
        assert!(WELCOME.iter().all(|c| c.common));
        assert_eq!(filter(WELCOME, "").len(), WELCOME.len());
    }

    /// The two New verbs are in both document tables as well, which is what makes "start a text
    /// document from the spreadsheet" reachable without going back to the welcome pane first.
    #[test]
    fn both_panes_can_start_either_kind() {
        for table in [SHEET, TEXT] {
            let ids: Vec<&str> = table.iter().map(|c| c.id).collect();
            assert!(ids.contains(&"doc.new-sheet"), "{ids:?}");
            assert!(ids.contains(&"doc.new-text"), "{ids:?}");
        }
    }

    /// Two rows sharing an id would run the same thing, and the pane's `run` match would pick one.
    #[test]
    fn no_two_commands_share_an_id() {
        for table in [SHEET, TEXT, WELCOME] {
            let mut ids: Vec<&str> = table.iter().map(|c| c.id).collect();
            ids.sort_unstable();
            let count = ids.len();
            ids.dedup();
            assert_eq!(ids.len(), count, "a duplicate id");
        }
    }

    /// A verb the page answers but the table never lists is a verb no palette row, button or key
    /// can reach — the handler is there and nothing calls it. Held in the direction that fails
    /// quietly: every id a pane's `run` matches on is in the table.
    #[test]
    fn every_verb_a_pane_answers_is_in_the_table() {
        let handled = |source: &str| -> Vec<String> {
            let from = source.find("pub fn run(&self, id: &str)").expect("a run");
            source[from..]
                .lines()
                .take(200)
                .filter_map(|line| {
                    let line = line.trim_start();
                    let rest = line.strip_prefix('"')?;
                    let (id, after) = rest.split_once('"')?;
                    let after = after.trim_start();
                    (id.contains('.') && (after.starts_with("=>") || after.starts_with('|')))
                        .then(|| id.to_owned())
                })
                .collect()
        };
        for (pane, table, source) in [
            ("sheet", SHEET, include_str!("sheet/mod.rs")),
            ("text", TEXT, include_str!("text/mod.rs")),
        ] {
            let ids = handled(source);
            assert!(ids.len() > 10, "{pane}: the scan found {ids:?}");
            for id in ids {
                assert!(
                    table.iter().any(|command| command.id == id),
                    "{pane} answers {id}, which its command table does not list"
                );
            }
        }
    }
}
