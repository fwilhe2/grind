<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# What this does not do

**Scope note.** This document was written for the spreadsheet in phase 7 and every unmarked
row below is still about it. Phase 10 added a second application, and the word processor's own
line lives in `doc/text-core.md` — element by element, with a test holding
`grind_text::implemented()` to it. What is repeated here are the rows a *user* would notice,
under "The word processor" in each section.

Phase 7 opens by stopping. This is the list the project exists for: not a backlog, not a
roadmap with the dates removed. A backlog is a promise; this is a boundary. Everything here
is either **never**, or **not yet with a named gate**, and the difference is stated for each
item rather than left to be inferred.

Three sections, in order of how binding they are:

1. **Never** — decided, and reopening one is a product decision, not a ticket.
2. **Not yet** — inside the feature line, unbuilt, with the phase that owns it.
3. **Built, with a limit** — a capability that exists and stops somewhere specific.

The rule for moving anything out of §1 is unchanged from `plan.md`: one item at a time, by
explicit decision, and it must survive loop C. Nothing moves because it was easy.

---

## 1. Never

### Not a spreadsheet feature at all

| Not doing | Because |
|---|---|
| **Macros and Basic** | A scripting host is a second product with a second security model. A document that computes is the goal; a document that *executes* is not. **Unchanged by `grind build`** (`doc/dsl.md` §2): a generator is a source file *beside* a document, run when an author types a command, and no code path that opens a document may evaluate anything — R11, checked against every manifest in the workspace by `build/tests/manifest.rs`. The row this feature would reopen is a script *inside* a file, and nothing here does that. |
| **Extensions** | An extension API freezes the core's internals into a contract. The core is 18 months old and the shape is still moving. |
| **OLE embedding** | Embedding another application's document means hosting another application. |
| **Change tracking** | Per-cell revision history is a data model of its own, layered under every mutation. Version control over `.fods` covers the real need — see `doc/cli-recipes-sheet.md`. |
| **External data sources** | A live connection to a database or another document — `office:database-source`-style live queries — is out of scope; a spreadsheet that is a database client is a different program. `table:database-range` itself is not this gap: it is the ODF element behind the autofilter (`grind_sheet::filter`) and "format as table" (`App::format_table`, `sheet/src/table_format.rs`), both read and written. |
| **Scenarios, goal seek, solver** | Three separate optimisation UIs over the same evaluator. The evaluator is the asset; the UIs are not. |
| **Sparklines** | A chart in a cell, with its own layout model, for a chart nobody reads. |

### Formats

| Not doing | Because |
|---|---|
| **Writing `.xlsx`** | Writing Excel means owning the Excel semantics this project was built to not have — the 1900 leap-year bug, a different error set, a different text→number rule. Reading it is a cheap escape hatch and stays *possible*; writing it is not. |
| **`.xls`** | Same, plus a binary format. |
| **Anything that is not ODF, for writing** | CSV is the exception for the spreadsheet, and it is in §2 because it carries no semantics to get wrong. Markdown is its counterpart for text, and grind writes it in place (`doc/markdown.md`): a `.md` opens as itself and Save writes back only the blocks that were edited, the rest as the file's own bytes. It writes only what Markdown can say — underline, colour, size, page setup and bookmarks are refused in a Markdown document rather than approximated, and dropped when an ODF document is exported (`grind text export-md`). A picture is the one thing Markdown cannot hold, so it goes in a file of its own beside the Markdown (or, asked for, a `data:` URI inside it), and its size is not written. |

### OpenFormula beyond the line

| Not doing | Because |
|---|---|
| **Large Group, wholesale** | Its complex-number functions and specialised conversions are the named example of the bloat the project exists to avoid, and stay out. The group is not only those, though: §2.3.4 also lists `IFERROR`, `SUMIFS`, `COUNTIFS`, `AVERAGEIFS`, `SEARCH`, `EDATE`, `IPMT`, `PPMT` and `HYPERLINK` — classic functions every corpus calls (`doc/function-coverage.md` §6). Those move one decision at a time like any other, and the ones that have are in `doc/small-group.md`'s second half. |
| **Entering array formulas** | A whole authoring surface — choosing the span, Ctrl+Shift+Enter in every window, a verb — for a construct §2.3.2 does not ask for. *Narrowed twice*: a **ForceArray parameter** (§6.3.4) is evaluated in array mode, every call inside it included (`sheet/src/formula/array.rs`); and an array formula **a file brings** is computed (`doc/ods-format.md` §4.4) — each cell of its span holds its element, it is written back as it came, a change to part of it is refused as LibreOffice refuses one, and clearing all of it removes it. Inline arrays (`{1;2;3}`, §5.13) are read, computed and written since 2026-12-05 (`doc/ods-format.md` §4.5). Still out: entering one, results that spill, and inserting or deleting rows on a sheet holding one. |
| **Quoted labels and automatic intersection (§5.10)** | Excluded by §2.3.2, and the second is the feature that makes a spreadsheet's meaning depend on where a formula sits. |
| **Regular expressions in criteria** | Wildcards are implemented (`wildcard.rs`); regexes are LibreOffice's own either/or, and picking the other branch doubles the surface of every criteria function. |
| **Medium Group, wholesale** | Not never — but never *as a block*. It moves category by category on evidence that a real week of use needed one, which is the same gate as anything else here. `ROW` and `COLUMN` (§6.13.29, §6.13.4) were the first two to move: R7's `fizzbuzz.fods` is eighteen copies of `IF(MOD(ROW();15)=0;…)` and recalculated to eighteen `#NAME?`. The classic band that needs no new machinery followed, on `doc/function-coverage.md`'s corpus measurements. The evidence for each is written down in `doc/small-group.md`'s second half, which is what the gate asks for. |

### Presentation

**A workbook from elsewhere is opened to be used, not reproduced.** Its
values, formulas, formats, cell styles, merges, column widths and row heights come in as
faithfully as the oracle can check them, and the comparison against LibreOffice's rendering
goes on finding real misreadings. What does not come in is the rest of a producer's look: an
imported sheet reads correctly and is drawn in this program's own way, and a difference that
leaves the data usable is not a defect. The rows below are that line.

| Not doing | Because |
|---|---|
| **Fonts** | LibreOffice rewrites `fo:font-family` into an `office:font-face-decls` reference, and nothing here can draw a glyph anyway (`doc/ods-format.md` §5.4). It comes back when a renderer exists, not before. A grid draws every cell in the window's own font at the document's sizes, so a column Excel fitted tightly to Calibri can show a number as `###` until it is widened — accepted. |
| **Excel's table styles** | A `<tableStyleInfo>`'s banding and header colours are Excel's presets, defined as data in Ecma-376 and drawn by LibreOffice at render time rather than written into ODF. The table's cells, its own direct formatting and its autofilter come in; its preset look does not, and *Format as Table* restyles it in this program's own. |
| **Pictures in a sheet** | A logo or image placed over a sheet is a drawing layer on top of the grid, with an anchor and its own save path. An imported one is counted with its drawing (`Dropped::Drawing`); an `.ods` keeps its own on save, as it keeps everything it does not read. |
| **Formatting within a cell** | A cell is one value in one look: bold or coloured runs inside its text are read as their plain text, counted on import (`Dropped::RichText`), and an `.ods` keeps its own runs on save until the cell's text is replaced. |
| **Computing on opening what a file left uncomputed** | A formula saved without its result (ClosedXML, openpyxl and other generators write them so) opens blank until *Recalculate*. Opening evaluates nothing — the import's rule, and the one that keeps an unedited save byte for byte. |
| **Conditional formatting beyond one rule type** | The general form is a rule engine with its own evaluation order. The one rule type — *this formula is true here, so draw the cell this way* — is **in**, and built (`doc/conditional-format.md`): a checklist whose ticks are nothing *but* a rule showed what leaving it out cost. Colour scales, data bars and icon sets stay here. |
| **Draw objects** | Shapes, connectors, text boxes and their layout model are a drawing application. |
| **Pivot tables** | Revisit *once*, later, as `plan.md` says — and only against a real use, because the honest version is an aggregation engine plus a UI plus a serialisation format. |
| **A chart's subtitle or footer** | Each is `rng:optional` and each is its own layout problem. Read past and dropped, like any other unmodelled optional element (`doc/chart-format.md`). A chart's own **title and legend** left this row: a chart of two series with no legend is one nobody can read. |

### The word processor

The full list is `doc/text-core.md`; these are the ones worth stating twice.

| Not doing | Because |
|---|---|
| **Sections and multi-column layout** | A section exists to give a run of content its own page geometry. Pages are set by `grind-print` (`doc/page-model.md`), one column wide, their geometry changing only where a master page does; content flowing in columns, or a region with its own geometry inside a page, is a page-layout program |
| **Text frames, a drawing canvas** | Positioned boxes with flow-around are a page-layout program |
| **Generated indices** — six of `text-content`'s sixteen alternatives | Each is a derivation with its own numbering and update rules, over content nobody edits by hand. Read and preserved; never authored |
| **Mail merge, forms, bibliography, master documents** | Each is a second product with its own data model |
| **Authoring change tracking** | Already never for spreadsheets, and the reason is stronger here. **But it survives a splice** — R6 means an opened document keeps it, and refusing to *author* change tracking is not the same as destroying it |
| **`.docx` writing** | The `doc/xlsx-import.md` asymmetry, for the same reason: one way in, never out |

---

## 2. Not yet

Inside the feature line, unbuilt, and each one is a gate rather than a wish. Nothing here is
half-built and hidden: **no shell can do any of it either**, which is why none of them are
CLI parity gaps.

| Not yet | Owner | Gate |
|---|---|---|
| **A CSV column typed by hand** | When a shell has a dialog to put it in — and **no window has one, by decision**: a window imports with `csv::Import::sniffed` and no prompt at all | The format itself is **built** — `grind sheet import-csv` / `export-csv`, `sheet/src/csv.rs` — with one field rule for the whole file plus `--text` and `--dates`. LibreOffice's import dialog has a type per *column*; the CLI shape for that is a flag naming columns and types, and until something can ask for one, a `grind sheet format` after the import says the same thing. |
| **Print to PDF — the spreadsheet** | **Built** (`doc/pdf-export.md` §9) | What the file says it prints is what prints: its ranges, page styles, scale, breaks and repeated rows. `grind sheet print-range` and `print-repeat` set the ranges and the repeated rows, as every window does from its selection. Changing a page style (paper, margins, scale, header) in grind waits for a request; `--paper` changes the paper of one export. |
| **Saving never makes an existing file worse — what is still refused** | **Built**, with a ratchet: `sheet/tests/never_worse.rs`, `text/tests/never_worse.rs` | A save that cannot splice is written *into the file it came from*: everything outside the body byte for byte (`grind_core::odf::envelope`), and inside it every block, row and cell nobody touched as the file's own bytes — a repeated row split around the row that changed, a restyled cell keeping its element (a hyperlink, rich text, an annotation in it) with a new style name, each list opening with its file's attributes, every element the model has no block for back where it was. What a save still cannot carry it **refuses**, with `Error::WouldLose` naming what would have gone, and every save is read back and compared with the document before it replaces anything. Refused today: renaming a sheet that a chart reads (the chart is regenerated whole, and its date axis, own number styles and the drawings grouped beside it would go — patching a chart's ranges in place is the fix), and an edit to a paragraph holding a field or anything else the model has no run for. **Restyling is held to it too**: a restyled cell's or run's new automatic style is the old one's own element, renamed, with only what the model owns rewritten (`envelope::patch_style`) — so a rotation, cell protection, a parent style, a conditional `style:map`, superscript or a language survive a click on Bold, a cell naming a common style directly keeps it as its new style's parent, and a style saying more than the model reads is never borrowed for a run that merely looks like it. A splice declares a style the file lacks at the end of the file's own automatic styles rather than regenerating the body for it. **Saving into the other form is held to the same rule**: it is a save into the document's own form, every guard included, moved across by `grind_core::odf::forms`, which carries every part — pictures inlined, embedded documents nested or lifted into `Object N/` — and refuses by name what the other form has no place for (Basic macros, version history, a signature, RDF metadata about the content, an embedded font, a part nothing points at). Only the projection starts from nothing, and `doc/projection-guide.md` §10 lists what it drops. |
| **Splicing a format or style change** | When a shell makes it the common edit | A new `style:style` has to be merged into the file's own `office:automatic-styles` — a second splice site and a pool. `sheet format` and `sheet style` regenerate. |
| **`calcext:` on the way out** | No gate; R4 allows it, R2 outranks it | `calcext:value-type` is not valid against the ODF schema, so an item earns its place only with a measured LibreOffice behaviour that cannot be had any other way. Read and ignored today. |
| **Incremental recalculation** | When a UI makes whole-document recalc feel slow: measured at 74 ms an edit for 50,000 formulas (`doc/speed.md`), `issues/typing-in-a-large-sheet.md` | `eval.rs:16`. `graph.rs` is in the plan and unbuilt on purpose; recursion-with-memoisation is the topological order today. |
| **Reading `.xlsx`** | **Phase 11 — done** (X0–X6), `doc/xlsx-import.md` | Built: `grind sheet import`, and every shell's Open. Scheduled by explicit decision: Excel is where other people's documents come from, and converting them today means driving a 400 MB office suite headless. One way in — writing `.xlsx` stays in §1. Read by its own filter rather than `calamine`, whose trade is written down in that plan. |
| **Reading `.docx`** | **Done**, `doc/docx-import.md` | Built: `grind text import`, and every shell's Open. Scheduled for `.xlsx`'s reason — people keep sending Word documents. One way in — writing `.docx` stays in §1. The filter writes ODF and lets `grind_text` read it, because a Word document's look lives in styles, list styles and a page the text model reads and never writes; it shares its container layer with the spreadsheet's (`grind-ooxml`). |

### The word processor

| Not yet | Owner | Gate |
|---|---|---|
| **Undo and redo across invocations** | A session file | `grind sheet --session` carries an undo stack between processes through `grind_sheet::Session`. Giving `grind text` the same means making `grind_text::Action` serialisable, which is a decision about the model rather than about the CLI. No shell can undo a text document either, so it is not a parity gap — `doc/cli-parity-text.md` records it |
| **Splicing an insertion, a deletion or a move** | When it is the common edit | R6 splices *content* edits today: retyping a paragraph, restyling one, changing its kind. Changing the block **sequence** regenerates, because splicing that means deciding where new bytes go and with what indentation, for a diff no longer obviously smaller. `grind_sheet` draws the line in the same place — a cell that did not exist regenerates too |
| **A table's own style, and its formulas** | The formula question when §5 answers it | Tables themselves are **built** now (`doc/text-core.md`), read, written, projected and drawn: a block carries the coordinate of the cell it is in, and a cell holds *blocks* exactly as the body does (rng:16126). The table's `table:style-name` — its column widths, borders and background — is read for showing (`table_look.rs`; the heading rows and the column widths alone can be set) and **carried through every save** as the file spelled it: an untouched table is written back as its own bytes, an edited one with every table, column, row and cell start tag it had. `table:formula` in a cell stays out for a harder reason: `doc/odt-format.md` §5's first `UNVERIFIED` question is whether a Writer table's formula is OpenFormula at all, and nothing may be built on an unanswered one |
| **A table nested inside a table cell** | A document that needs one | Read, and *flattened*: the inner table's paragraphs become paragraphs of the cell holding it, so the text is kept and the inner structure is not. The alternative was worse — a nested table splits the outer table's run of blocks in two, and a flat model cannot then say which half is which (`text/src/model.rs`, `Cell`) |
| **Footnotes, fields, any index but a table of contents** | Somewhere to put one | A footnote is a run holding its paragraphs; **printed pages place it** (`doc/odt-format.md` §5c fact 67), so the pages every graphical shell edits on show it. The CLI and every window insert one, edit its text and delete it, and every edit counts the marks again as Writer does (fact 92); a window asks for a note's text rather than putting the caret in it (`doc/text-core.md`, *Footnotes and endnotes*, decision 9). A note holding a field, a picture or a list is moved and deleted but not edited. A table of contents is made (`doc/table-of-contents.md`); an alphabetical index, a list of figures and a bibliography are read and carried |
| **`style:parent-style-name`** | Before a shell shows formatting | Not followed, as for cells — but it matters far more here, because text documents are built on a named-style hierarchy and not following it loses most of a document's formatting rather than one number format |
| **Style *definitions* — writing `office:styles` back** | With `style:parent-style-name`, above | The model carries a style's *name* and never its properties, so there is nothing for the writer to declare. Loop C measured what that costs: a name this build invents does not survive LibreOffice, because an undeclared name is not a style (`doc/odt-format.md` §5b) |
| **A paginated *editing* view** | **Built** (`doc/page-model.md`) | The gate was a week of use proving the continuous view insufficient, and the author called it. The editor shows pages set by the engine that writes the PDF (`doc/pdf-export.md`), so the screen is what prints; pages are still derived and never stored. The differential that will keep pagination honest is loop G (`doc/pdf-export.md`; loop D is the xlsx filter's), which waits for the oracle image to carry the bundled faces |
| **Right-to-left layout (bidi, UAX #9)** | A real RTL document somebody wants to edit | **An explicit exclusion, not an oversight** (`doc/text-layout.md`, decision 1). Layout is left-to-right only: `unicode-bidi` is not taken, and a document with Hebrew or Arabic in it lays out as though it were LTR, which is *wrong for that document* rather than merely unstyled. Affordable only because of R6 — such a document is still read, preserved byte-for-byte and written back correctly, so the file is right and only the view is wrong. `style:writing-mode` (rng:2864) is preserved and never consulted. Reopening means taking `unicode-bidi` at the layout engine's existing seam and answering what caret movement means in mixed-direction text — logical or visual — which is a question worth answering with a document in hand rather than guessing now |

---

## 3. Built, with a limit

Capabilities that exist and stop somewhere specific. Each limit is named where it lives in
the code, and this table is an index rather than a second source of truth.

| Capability | Stops at | Where |
|---|---|---|
| **Locales** | The decimal separator and the grouping separator — a format's own, or the **document's** (`grind sheet locale`, *Document Settings…*), which decides every unmarked number shown and every number typed (`1,5` in a German document). Switzerland's apostrophe, Portugal's space and India's lakh grouping are wrong, so none of them is offered by a picker (`locale::KNOWN`). **A number inside a formula is ISO in every locale** — `=A1*1.5`, never `=A1*1,5` — since a formula is stored in ODF's own syntax and a second, localised display grammar is its own project. | `locale.rs:16` |
| **CSV encodings** | UTF-8, with a byte-order mark stripped as the encoding signature it is. Anything else is refused by name with `iconv` in the message, because a guessed encoding is silent when it is wrong and every wrong guess is a document full of mojibake. `encoding_rs` is the upgrade, and no file has asked for it yet. The rule is one function and one sentence, said the same way by the CLI and by all four shells. | `csv::decode`, `csv::NOT_UTF8` |
| **A CSV date** | ISO 8601 under `--dates`, and nothing else. `15/03/2026` and `03/15/2026` are the same characters meaning two different days and the file does not say which, so they stay text — the guess is how a date column gets corrupted, not how it gets imported. | `csv::dated` |
| **A CSV import's size** | One edit: `MAX_EDITED_CELLS`, a whole column's worth (1,048,576 cells), refused above it. Every cell is an undo entry's worth of inverse, which is what bounds it; a bigger file is a generator's job (`doc/dsl.md` layer 1) or two commands. | `App::import_csv` |
| **Sort** | One range, by its own columns, rows only — no sorting left to right, no custom orders (Monday before Tuesday), no natural order (`a2` before `a10`), and nothing outside the range rewritten, as LibreOffice does by default. A range with a merged cell or a checkbox in it is refused, and so is one past `MAX_EDITED_CELLS` cells, since each moved cell is an undo entry. The formula engine's own `<` on text still folds case and compares code points. | `doc/sort.md` |
| **Month and weekday names** | English, whatever the document's locale says. | `numfmt/` module docs |
| **Text→number conversion** | ISO 8601 only, *inside a formula*. Part 4 §6.3.6 makes it `HOST-LOCALE`-dependent, so LibreOffice reads `"0,005"` as a number in a German document's formula and this does not. Typing into a cell is a different door and does read the document's locale. | `date.rs` |
| **A date a formula computes** | Displays as its serial until the cell is formatted — the subtype belongs in `formula::value` (§4.3.3), not in `numfmt`. | `datetime.rs:15` |
| **Preset date formats** | The ISO spelling. The model holds `DD.MM.YYYY` fine; nothing can ask for one. | `numfmt::preset` |
| **Accounting formats** | `*x`, which fills the column with a character, and `_x`, a blank as wide as one, are dropped and the rest of the format kept, so amounts do not line up as Excel's do. ODF has the first (`number:fill-character`) and only LibreOffice's extension the second; both depend on the column's width when the cell is drawn. | `numfmt/code.rs`'s `Unspellable` |
| **`style:map`** | Read, rendered and round-tripped; `sheet format` cannot build one. | `numfmt/` module docs |
| **`style:parent-style-name`** | Not followed. A cell style inheriting its data style from a parent loses the format. | `read.rs:622` |
| **Border widths** | Compared numerically in loop C, because LibreOffice re-quantises them (`0.5pt` → `0.51pt`). | `style.rs` |
| **Wrapped text, on screen** | Wraps inside its own cell and clips at the row height, because every row is one line tall until the model carries heights. A font size larger than the row clips for the same reason. | `grid.rs`'s `draw_cells` |
| **Comments on cells** | One `office:annotation` per cell: its text, author, date and whether it stays shown, read from ODF and from Excel, written, spliced and projected (`grind sheet comment`). Plain text: a file's own formatting in one stays until the text is changed. **No replies**: a thread from Excel is its first text, a thread LibreOffice wrote is kept, and changing the text it answers is refused. grind signs and dates one only when told to. | `Sheet::comments`, `doc/ods-format.md` §3.9 |
| **Links in cells** | `text:a` in a text cell: the characters it is on and its address, read from ODF and from Excel, written, spliced and projected (`grind sheet link`). Set on a whole text only; one a file has on part of a text is kept until the text changes. A link over a tab, a line break or several spaces is one on each side, since LibreOffice loses what stands for them in a link. **Text only**, as in LibreOffice, which keeps none on a number or a formula: from Excel such a link is counted as lost. A target frame, a title and a visited style are kept until the text or the link changes, then go. grind opens and fetches nothing. | `Sheet::links`, `doc/ods-format.md` §3.10 |
| **What a cell accepts** | `table:content-validation`: a whole or decimal number, a date, a time, a length of text, a list written out or taken from cells, or a formula, with the messages for a selected cell and for a refused entry, read from ODF and from Excel, written, spliced and projected (`grind sheet validate`). It is asked of **what is typed**, by `App::enter`, so every client refuses alike; a paste, a fill and an import go in as they are, and emptying a cell is never refused. It is not protection. A condition LibreOffice does not read is kept and refuses nothing. A macro in place of a message is kept and never run, and changing its rule is refused. A list without its button is written with the schema's `none`, which LibreOffice shows with one. | `Sheet::validations`, `doc/ods-format.md` §3.11 |
| **Checkboxes in cells** | The one form control carried: a `form:checkbox` drawn in a cell and linked to a cell, read from ODF and from Excel's VML, written, spliced, projected, drawn in every shell, and ticked by a click or Space — which writes the linked cell, so a formula counting the ticks follows. Every **other** form control (a button, a list, a spinner) is not modelled: an ODF file keeps it byte for byte (R6), and the `.xlsx` import counts it as `FormControl`. **Adding or removing a checkbox is the CLI's** (`grind sheet checkbox`); a shell ticks one and does not make one. A checkbox's caption is carried and not drawn. | `Sheet::checkboxes`, `doc/ods-format.md` §3.5 |
| **Merged cells** | Carried, read, written, spliced, projected, imported from `.xlsx` and drawn as one cell in every shell, with a Merge/Unmerge verb in each. What a covered cell holds is **kept and not drawn**, as LibreOffice keeps it, and comes back on unmerge. A selection **extended** across a merge is not grown to take in the whole of it — its corners stay where the keys or the drag put them, which is a smaller selection than LibreOffice's and never a wrong one. A *wrapped* merge does not grow its rows, and a merge does not spill text into its neighbours. | `Sheet::merges`, `nav::through_merges` |
| **Formatting a whole column** | Formats the column's *used* part — and copies it, rather than a million lines. A real column default is `table:default-cell-style-name`, which the reader honours on the way in and the model cannot yet write. | `nav::target` |
| **The default colour palette** | Seventeen named colours (<https://clrs.cc/>, `style::PALETTE`) offered by a shell's swatches and `sheet style --color`. A *default, not a limit*: any `#rrggbb` is still accepted, a GUI's *Custom…* opens a colour dialog, and a document's own colour is kept whatever it is. What is deliberately absent is a *user-editable* palette, which needs settings a shell does not have yet. | `style.rs` |
| **The format picker's vocabulary** | Exactly `numfmt::preset`'s parameters, which is what makes GUI- and CLI-formatted documents identical. A document's format that is outside it — `DD.MM.YYYY`, a two-branch currency — is kept, rendered, and reported as one the picker cannot build (`Format::is_preset`) rather than silently replaced. | `ui_sheet_gtk/src/formatting.rs` |
| **`NOW` / `TODAY`** | UTC, not the host's local time. | `date.rs:283` |
| **String comparison** | Code-point order after case folding, not locale collation. §6.4.9 permits it. | `eval.rs:503` |
| **Corrupt-zip recovery** | Unbuilt. No corpus file needs it, and it belongs with the spec's explicit repair mode. | `core/src/odf/package.rs:108` |
| **Loop C's `back` direction** | Skips formula-bearing documents. | `roundtrip.rs` |
| **Named expressions** | One flat map, so a sheet-local name is visible document-wide. | `model.rs:258` |
| **Autosave** | The macOS shell only, by platform convention (`doc/macos-shell.md` decision 5): `NSDocument` saves in place as it goes, and Versions and Revert keep what came before. Every other client saves when it is asked to — a GNOME, Windows, terminal or browser user expects that, and a save there is one line of diff (R6) because they asked for it. An import is never autosaved beside its workbook in either case: it opens untitled. A recovery copy (`doc/recovery.md`) is not this: it leaves the document alone, and is offered only after a crash. | `ui_mac/src/document.rs` |
| **Deleting a sheet** | Formulas naming it are not rewritten, so they go stale and recalculate to an error. Visible rather than silent: every write warns, `sheet recalc` counts it, and `grind sheet lint`'s `missing-sheet` names each one. *Renaming* one no longer belongs here — it carries its formulas, named expressions and chart ranges with it (`doc/dsl.md` §6.5). | `App::remove_sheet` |

### The word processor

| Capability | Stops at | Where |
|---|---|---|
| **R6's diffable write** | *Content* edits to blocks the file already spells. Opening a document and saving it returns its bytes exactly; editing one paragraph changes one line; a structural change regenerates and loses what the model does not carry | `text/tests/diffable.rs` |
| **Nested `text:span`** | Flattened on read, composing the style names into one. Lossy for the *names*, lossless for the rendering — and only reachable at all for a paragraph somebody edited, since R6 never rewrites one nobody touched | `doc/text-core.md` |
| **Lists** | Flattened into the block sequence with a depth; a regenerating save folds them back from the depths *and* from what each block was read in — lists that follow one another stay several, each opening with the file's own attributes, and a header, an item's start value and an item's second paragraph are kept. Both are **read for showing** — every item wears its list style's number or bullet (`grind_text::numbering`, derived, never stored) — and a list this build opens is written with a bullet list style of its own (`Lgrind1`), since one naming no style is drawn by LibreOffice with no mark at all | `model::BlockKind` |
| **Headings** | Read at any level — the schema's `positiveInteger` has no ceiling — and authored at 1–6 | `doc/text-core.md` |
| **What LibreOffice actually does** | Unmeasured. `doc/odt-format.md` §5 is six named questions, all `UNVERIFIED`, and none of them may be implemented until one carries a citation | `doc/odt-format.md` §5 |

The `ponytail:` comments are the full ledger and outnumber this table; these are the ones a
*user* would notice.

---

## The point

Every row above is a thing that will not be in the way — of the code, of a reviewer, or of
someone deciding whether this program does what they need. A feature list that ends is only
credible if the ending is written down, and this is where it is written down.
