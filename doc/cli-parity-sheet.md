<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# CLI parity — `grind sheet`

> **Whatever any GUI can do, the CLI can do. A UI-only feature is a bug.**
> — `doc/plan.md` rule 4, `CONTRIBUTING.md` §4

This file is that rule made mechanical, **for the spreadsheet**. Every public method of
`grind_sheet::App` appears below exactly once, with the command that reaches it or the reason
it is not reachable. `cli/tests/parity.rs` reads `sheet/src/lib.rs`, `sheet/src/app/` and this
file, and fails the build when they disagree — so adding a capability to the core without
exposing it breaks CI, and so does deleting a command that this file still claims.

One of these per application (doc/suite.md's **R9**): the test drives a registry of
(application, core source, parity document) triples, so `grind-text` arrives as three lines
there and a `doc/cli-parity-text.md` beside this one — never as a second section here, because
two apps sharing one document would pass every check while covering half as much.

It is the same mechanism `doc/small-group.md` uses against `funcs::implemented()`: a
checked-in document that the code is tested against, rather than a promise in prose.

Format: one bullet per method, `` - `method` — how ``. "not exposed:" must be followed by a
reason; the test checks that too, because an unexplained exemption is how a ratchet quietly
stops ratcheting.

## Editing

- `enter` — `grind sheet set` (the typing rule: `=` a formula, `'` text, empty clears, `--recalc`
  recalculates the document in the same undo step)
- `entry_offer` — not exposed: the label of a button beside a message, and `set` prints the
  message with the date or the number to type instead
- `take_entry_offer` — not exposed: the same button pressed; `set` enters what the message names
- `enter_range` — `grind sheet paste <anchor> <tsv>`, or `-` to read the rows from stdin;
  `--transpose` turns them into columns first (`clip::transpose`, *Paste Transposed*)
- `paste_operation` — `grind sheet paste <range> <tsv> --op add|subtract|multiply|divide`, the
  pasted numbers combined with the cells under them
- `import_csv` — `grind sheet import-csv <csv> [--at <anchor>]`, or `-` for stdin: the same
  paste with a parser in front of it. `--delimiter` (sniffed when absent, so a comma, semicolon
  or tab file all just open), `--locale` for `1.234,50`, `--text`, `--formulas`, `--dates`,
  `--trim`. One undo entry for the whole file, formats included
- `fill` — `grind sheet fill <source> <range>`, replicating one cell across a rectangle with its
  relative references shifted and its absolute ones left alone — "extend a calculation into
  the next cell". Fill Down and Fill Right in a window are this for each column or row, as one undo step
- `insert_rows` — `grind sheet insert-rows <cell> [--count N]`, above the cell's row
- `delete_rows` — `grind sheet delete-rows <cell> [--count N]`, from the cell's row down
- `insert_cols` — `grind sheet insert-cols <cell> [--count N]`, left of the cell's column
- `delete_cols` — `grind sheet delete-cols <cell> [--count N]`, from the cell's column right
- `sort` — `grind sheet sort <range> [<column>[:desc]…] [--header|--no-header] [--case]
  [--order <column>=<cells>]`, the rows ordered by those columns, a tie on one decided by the next; one
  cell sorts the block around it and a heading is guessed unless a flag says; `--order`, repeatable,
  takes the order of a column's text from a named range or an address (`doc/sort.md`)
- `extend` — `grind sheet extend <range> <to>`, a fill-handle drag: each line of the range goes
  on as a series where it defines one, and is repeated otherwise
- `preview` — `grind sheet eval <address> <formula>`, which stores nothing and writes nothing
- `check_formula` — `grind sheet eval`, which refuses what `set` would, with the same message
- `overlay` — `grind sheet eval … --with ADDRESS=VALUE`, repeatable: a cell holding something
  else for one evaluation, read by the typing rule, never stored (`doc/formula-workbench.md` §3.3)
- `trace` — `grind sheet eval <address> <formula> --trace`: the same evaluation taken apart, one
  sub-expression a line with what it comes to in place (`doc/formula-workbench.md` §3.2)
- `dependencies` — `grind sheet dependencies <cell> [--depth N]`: what the cell reads and what
  reads it, as two trees, with what each cell shows, cycles marked, and why it may be incomplete
- `null_date` — not exposed: the day a file counts from says nothing to a person. Every command
  shows and takes dates as dates
- `error_cause` — not exposed separately: `grind sheet eval --trace` already shows the traced
  cell values; this is the concise status-line reading for a selected cell in a window
- `set_cell` — not exposed directly: `grind sheet set` goes through `App::enter`, which is the
  typing rule every shell shares and which *replaces* whatever the cell held, formula
  included. `set_cell` is the primitive underneath it, and the one shape that can leave a
  value sitting beside a formula that disagrees with it — which is the state `stale` exists
  to report, not one a user asks for.
- `set_formula` — `grind sheet set` with a value starting `=`, through `App::enter`
- `clear_formula` — `grind sheet clear --formula-only`
- `clear_range` — `grind sheet clear <range>`
- `clear_shown` — not exposed separately: a window's selection leaves out the rows a filter hides, where a command names its cells.
  `grind sheet filter` prints which rows those are, and `clear` takes the ranges between them
- `fill_shown` — as `clear_shown`, for `grind sheet fill`
- `extend_shown` — as `clear_shown`, for `grind sheet extend`
- `style_shown` — as `clear_shown`, for `grind sheet style`
- `format_shown` — as `clear_shown`, for `grind sheet format`
- `paste_shown` — as `clear_shown`, for `grind sheet paste`
- `paste_operation_shown` — as `clear_shown`, for `grind sheet paste --op`
- `clone_formatting_shown` — as `clear_shown`, for `grind sheet clone-format`
- `replace` — `grind sheet replace <needle> <replacement>`, with `find`'s three narrowing flags
  and `--recalc`. One undo step for the whole document; every changed cell is re-read by the
  typing rule, and a formula the replace would break is left alone and named on stderr
- `set_style` — `grind sheet style` (and `grind sheet style <range>` with no options to clear one)
- `set_format` — `grind sheet format` (and `grind sheet format <range> general` to clear one)
- `clone_formatting` — `grind sheet clone-format <file> <source> <target>`: style and number
  format, the source repeated across the target, or its size from a one-cell target; every
  window's Copy and Paste Formatting (`:yank-format`/`:put-format`, Copy/Paste Style on the Mac)
- `set_col_width` — `grind sheet width <columns> <length>` (and `--clear` to drop one)
- `set_row_height` — `grind sheet height <rows> <length>` (and `--clear` to drop one)
- `fit` — `grind sheet fit [tracks]`: `fit::plan` measured in the bundled Liberation faces —
  columns to what they hold (`doc/fit.md`), named rows given back to their content; with no
  tracks, every sheet whole, where a row keeps a height its text suits. One undo step per sheet
- `show_fit` — a window's fit on opening (the setting `view.fit-on-open`), shown and never written:
  the CLI shows nothing, so the fit a window would show is `grind sheet fit --dry-run`'s
- `shows_fit` — whether that view is up: a window's View ▸ Fit on Open tick; nothing to ask
  without one
- `hide_fit` — turning Fit on Open off in a window: `grind settings set view.fit-on-open off`
- `keep_fit` — Keep These Sizes, which writes the fit shown: `grind sheet fit`
- `set_col_hidden` — `grind sheet hide <columns>` (and `--unhide` to show it again)
- `set_row_hidden` — `grind sheet hide <rows>` (and `--unhide` to show it again)
- `set_filter` — `grind sheet filter <range> COLUMN=VALUE… 'COLUMN>NUMBER'…` (and
  `grind sheet filter --clear`)
- `filter` — `grind sheet filter` with no range, which prints each sheet's filtered range and what it
  compares
- `filter_list` — a filter button's list, with its search: `grind sheet filter` names its values
- `set_checkbox` — `grind sheet checkbox <cell> [--link <cell>] [--label <text>]`, and
  `--remove`
- `checkboxes` — `grind sheet checkbox` with no cell, which prints every checkbox on every sheet
- `toggle_checkbox` — `grind sheet checkbox <cell> --toggle`
- `set_comment` — `grind sheet comment <cell> <text> [--author <name>] [--date <date>]
  [--show|--hide]`, and `--remove`
- `comments` — `grind sheet comment` with no cell, which prints every comment on every sheet; with a
  cell alone, that one
- `set_link` — `grind sheet link <cell> <address> [--text <text>]`, and `--remove`
- `links` — `grind sheet link` with no cell, which prints every link on every sheet; with a cell
  alone, that cell's
- `rules` — `grind sheet rule` with no condition, which prints every conditional-format rule on
  every sheet, numbered per sheet in priority order
- `add_rule` — `grind sheet rule <range> <condition> --background … | --color … | --bold …`
- `remove_rule` — `grind sheet rule <sheet> --remove <n>`
- `set_rules` — `grind sheet rule <range> --clear`, which sets the sheet's rules to the ones that
  do not touch the range; every other edit of the list is `add_rule` and `remove_rule` in turn
- `bars` — `grind sheet data-bar` with no range, which prints every data bar on every sheet,
  numbered per sheet
- `set_bars` — `grind sheet data-bar <range>… [--color …] [--negative …] [--from …] [--to …]
  [--axis …] [--axis-color …] [--shortest …] [--longest …] [--solid] [--no-number] [--by-column]`,
  which adds one, or with the last one for each column, and the same with `--edit <n>`, which
  changes one
- `remove_bar` — `grind sheet data-bar <sheet> --remove <n>`
- `set_validation` — `grind sheet validate <range> --list … | --from <range> | --whole <test> | …`
- `clear_validation` — `grind sheet validate <range> --clear`
- `validations` — `grind sheet validate` with no range, which prints what every rule on every sheet
  accepts; with a range alone, the rules on it
- `validation_at` — `grind sheet validate <cell>`
- `merge` — `grind sheet merge <range>`
- `unmerge` — `grind sheet merge <range> --unmerge`
- `merges` — `grind sheet merge` with no range, which prints every merged range on every sheet
- `merge_at` — `grind sheet merge` with no range: the same list, from which the merge holding any
  one cell is read off. A shell asks per cell to land the cursor on a merge's top-left cell; a
  command line has no cursor
- `hidden_rows` — the same listing's `hides` column, in 1-based row numbers
- `shown_rows` — the rows that column does not name
- `format_table` — `grind sheet format-table <range> [--no-header] [--totals [FUNC]] [--name NAME]`:
  a filter, alternating row shading, an optional totals row and a named range, one composite
  batch built entirely from the constructs `set_filter`/`set_style`/`set_formula`/`set_name`
  already write (see `sheet/src/table_format.rs`) — there is no persisted "table" object and so
  no un-format command to match. `--totals` alone is a sum; `--totals FUNC` names the aggregate
  (`TotalsFunction`: sum, average, count, count-numbers, min, max, stdev, var — Excel's own
  totals-row list, every entry of which is a Small Group function), one for the whole row, and a
  column the aggregate cannot answer for is left blank rather than given a cached error
- `set_name` — `grind sheet name <name> <address-or-=expression>`
- `clear_name` — `grind sheet name <name> --delete`
- `rename_name` — `grind sheet name <name> --rename <new>`, the named-expression half of
  `doc/dsl.md` §6.5's Rename row: every formula and every other name that uses it follows, in one
  `Action::Batch`, rewritten through `formula::rename::rename_name` — an AST substitution, so the
  function `RATE(…)`, the longer name `rate_2` and the string `"rate"` are left alone. The count
  of rewritten uses goes to stderr, as `rename_sheet`'s does
- `extract_constant` — `grind sheet extract <file> <cell> <number> --to <cell> --name <name> [--nth K]`:
  the number moves into an empty cell, the cell is named, and the formula reads the name, in one
  `Action::Batch`; refused when the formula would compute something else (`doc/calc.md` §4.2)
- `inline_name` — `grind sheet name <name> --inline`, `doc/dsl.md` §6.5's Inline row: the
  definition is written into every formula and every other name that uses it and the name is
  deleted, in one `Action::Batch`, through `formula::rename::inline_name` — the same substitution
  as `rename_name` with the definition's tree in place of a new name. Refused when the name uses
  itself or a formula that does not parse spells it; the count goes to stderr
- `set_locale` — `grind sheet locale <file> <tag>` (`de-DE`, `fr`, `pt-BR`), and `--clear` to
  state none; `grind sheet new --locale <tag>` makes a document born with one, so it opens with
  nothing to undo. Document-level, like a name, and one undo entry: every number with no format,
  or with one that names no locale of its own, is spelled the new way at once, and a number
  typed afterwards is read the new way (`doc/ods-format.md` §5.2)
- `normalize_locale` — `grind sheet normalize-locale <file> [--to <tag>|none] [--recalc]`: every
  format whose own locale spells numbers otherwise follows the document's, and every text cell
  `grind lint` reports as `number-as-text` becomes its number, in one undo entry; the ambiguous
  cells go to stderr, listed and left alone. Every window's *Normalize Number Locale* is the same
  call with no `--to`
- `add_sheet` — `grind sheet add [<name>]`
- `fresh_sheet_name` — `grind sheet add` with no name, which is the name every window's Add Sheet
  offers: the first `SheetN` no sheet already has, compared without regard to case
- `rename_sheet` — `grind sheet rename <sheet> <name>`, which carries every reference that named
  the old sheet with it: formulas, named expressions and chart ranges, in one `Action::Batch` so
  `grind sheet undo` takes the whole rename back (`doc/dsl.md` §6.5). It returns how many
  references were rewritten, and the command says so on stderr — stdout stays the report a
  script parses
- `remove_sheet` — `grind sheet remove <sheet>`
- `move_sheet` — `grind sheet move <sheet> <position>`, counting from 1 as the tabs are read;
  every window's dragged tab
- `recalc` — `grind sheet recalc`
- `stale` — every command that writes: the warning on stderr, and the `stale` field of its
  JSON report. Not a command of its own, because the answer is only interesting *after* an
  edit — asking it of an untouched document is what `grind sheet recalc --dry-run` is for.
- `add_chart` — `grind sheet chart-add [--from <range>] [--type bar|line|pie|area] [--categories
  <range>] [--series <range>[=<label-range>]]… [--clockwise <bool>] [--reversed <bool>] [--title
  <text>] [--legend none|end|bottom|top|start] [--x-axis-label <text>]
  [--y-axis-label <text>] [--x-tick-labels <bool>] [--y-tick-labels <bool>] [--x-gridlines
  <bool>] [--y-gridlines <bool>] [--y-min <number>|auto] [--y-max <number>|auto] [--y-log <bool>]`
  (`doc/chart-format.md`) — one `chart::Spec`, with every flag
  given overriding what `--from` read
- `suggest_chart` — `grind sheet chart-add --from <range>`: the same `chart::guess` the
  window's Insert Chart opens on, inserted as it stands unless a flag overrides a piece of it.
  The window's *Series in* and *first row/column is labels* answers are its `shape` argument;
  the CLI says the same things with `--series` and `--categories` rather than with a second
  vocabulary for them. Its *Reverse Order* is `--reversed`
- `edit_chart` — `grind sheet chart-edit <index> [--type bar|line|pie]
  [--categories <range>] [--series <range>[=<label-range>]]… [--clockwise <bool>] [--reversed
  <bool>] [--title
  <text>] [--legend none|end|bottom|top|start] [the same axis flags]` — what a chart *is*, changed after the fact in the vocabulary a user types;
  every flag left off keeps what the chart already has, and its position stays
  `chart-reshape`'s
- `charts` — `grind sheet chart-list`
- `remove_chart` — `grind sheet chart-remove <index>`
- `reshape_chart` — `grind sheet chart-reshape <index> --x --y --width --height`
- `set_chart_style` — `grind sheet chart-style <index> [--x-axis-label <text>]
  [--y-axis-label <text>] [--x-tick-labels <bool>] [--y-tick-labels <bool>]
  [--x-gridlines <bool>] [--y-gridlines <bool>] [--y-min <number>|auto] [--y-max <number>|auto]
  [--y-log <bool>] [--series-color <series>=<color>]…
  [--point-color <series>.<point>=<color>]…` — everything an axis carries, and the colour a
  bar or line series, one bar, or one pie slice gets, overriding `series_color`'s default
  cycle
  (`doc/chart-format.md`)
- `shown_as` — not exposed: it is `sheet format` without the write, and its answer is a sample
  for a picker to show while a person is still choosing. The CLI's way to see a format on a cell
  is to set it — on a copy, if need be — and `sheet get` it, which is the same renderer.
- `preview_chart` — not exposed: it is `chart-add`/`chart-edit` without the write, and what it
  returns is something to *draw*. The CLI's preview of a chart is to add it to a copy and
  `chart-export` it.
- `chart_data` — `grind sheet chart-export <index> <out.svg|out.png>` draws it, as every window's
  *Export Chart…* does (`doc/chart-format.md`, Export)

## History

- `undo` — `grind undo`
- `redo` — `grind redo`
- `can_undo` — `grind info`, and the `can_undo` field of every JSON report
- `can_redo` — `grind info`, and the `can_redo` field of every JSON report
- `undo_name` — `grind info`, which prints `undo: Typing in B4`, and the `undo` field of every JSON
  report
- `redo_name` — the same, as `redo:` and the `redo` field
- `touched` — not exposed: it is where a window lights up what an undo brought back, and the
  CLI draws nothing; `grind diff` says what changed between two files
- `undo_offer` — not exposed: it is what a window's passing message says after a destructive
  edit, with Undo on it; each CLI command already prints what it did, and `grind undo` takes it
  back
- `session` — written by every command when `--session` is given
- `restore_session` — read by every command when `--session` is given

## Documents

- `open_file` — every subcommand that takes a file
- `open_bytes` — not exposed: the CLI has a filesystem, and this is its twin for shells that
  do not (`doc/plan.md` rule 5). `grind convert` covers the same ground for a user.
- `save_file` — `grind sheet new`, `grind sheet set`, `grind sheet clear`, `grind sheet recalc`, `grind convert`
- `source_form` — not exposed: every command saves a file in the form it has; this tells a shell
  without a filesystem which that is
- `copy_to_write` — not exposed: a window's recovery copy (`doc/recovery.md`). A command saves
  what it did before it ends.
- `is_cut_short` — said on standard error by every command that opens such a file.
- `save_bytes` — not exposed: the `*_bytes` twin of `save_file`, for shells without a
  filesystem. Nothing a user can ask for is missing while `save_file` is here.
- `set_anonymous` — `--anonymous` on any command that saves, and the setting
  `identity.anonymous` for every one
- `meta` — `grind meta`, which reads the same fields from the file
- `set_meta` — `grind meta <file> --title … --subject … --description … --keyword … --author …`,
  which writes the same fields into the file
- `project` — `grind sheet project`, which prints the document as its projection
  (`doc/dsl.md` §3): the same plain text a `.grind` file holds and a shell's code view shows,
  from the same function. `--tokens` prints the token map and `--anchors` the span map, one
  line each — the two things §6 is built on, made readable before any shell draws them.
  Reading a projection back needs no verb: `grind_core::kind` sniffs the form from the bytes,
  so every command already takes one.
  `grind project` is the suite-level twin: the kind is read out of the file, for a caller
  such as git's `textconv` that cannot say it, and the output is this verb's.
- `source_anchors` — `grind sheet project <file> --anchors --as-read`: the span map of the
  `.grind` as somebody wrote it rather than of the projection this build writes, in
  `--anchors`' own shape, so an editor can find an address in the text it has open. Empty for
  a document read from another form, which the flag reports as an error. `grind lsp` is its
  other caller (`doc/init.md` §5)

## Reading

- `diff` — `grind diff <before> <after>`, the suite-level verb, which reads the kind out of both
  files; cell by cell: edits apart from the cells they recomputed, sheets added, removed and
  renamed, restyled ranges and names. `--format json` for scripts and `--exit-code` to fail when
  they differ
- `merge_changes` — `grind merge <base> <mine> <theirs> -o <out>`, the suite-level verb, which reads
  the kind out of the files (`doc/merge.md`); cell by cell, and recalculated. Each clash is listed with both versions,
  with nothing written and exit status 1, or settled by `--prefer mine|theirs`. Also a git merge
  driver, as its help says
- `find` — `grind sheet find <needle>`, one `Sheet1.B2<TAB>input text` line per cell;
  `--match-case`, `--whole-cell`, `--sheet <name>` and `--in <range>` narrow it — the last
  is how a find bar's *Replace* reaches the one cell it is on. What it searches is each
  cell's input text — the formula bar's — so `SUM` finds `=SUM(B2:B9)`
- `get_viewport` — `grind sheet view` (its display text is what `view` prints; `--raw` prints the
  stored values instead), and `grind sheet get`, which is one cell's viewport
- `get_viewport_to_measure` — `grind sheet view`: the same rectangle with no misspellings
  marked, which `view` never prints; a window fitting a sheet reads every cell this way
- `get_viewports` — `grind sheet view`, one rectangle at a time: several are what a window with
  frozen rows or columns reads together
- `get_viewport_with` — `grind sheet view --roles` / `--names` / `--formulas` / `--findings`,
  which print `doc/view-modes.md`'s derived overlays instead of the values: what each cell *is*,
  what it is *called*, what computes it, and which lint rules it breaks — every cell a finding is
  about, where `lint` names a group once. `--format json` carries every column of every cell at once, so
  "find every magic constant in this repository" is a shell loop rather than a feature request.
  The view mode is a **reading** of a document and writes nothing to it, which is why the CLI is
  not a formality here — it is the accessible surface for a feature whose entire output in a GUI
  is colour (`doc/view-modes.md` §4.6).
- `export_csv` — `grind sheet export-csv [range] [--out <path>]`, writing what each cell
  *shows* — so a date leaves as a date — or the formulas behind them with `--formulas`.
  `--delimiter`, `--quote-all`, `--crlf` and `--bom` are the four knobs a receiving program
  ever needs; with no range, everything the sheet uses
- `printing` — `grind sheet export-pdf <out> [--sheet <name>] [--paper a4]`, which prints by it: the
  print ranges, repeated rows and columns, page breaks and page style of each sheet
- `formula` — `grind sheet get --formula`
- `named_formula` — `grind sheet view --formulas --names`, the same formula read through the
  document's names: `=tax_rate*subtotal` where the file stores `=[.B2]*[.B7]`
  (`doc/view-modes.md` §3.3). Substitution is by resolved **area** rather than by matching the
  reference text, so a name stored absolute and qualified is still found by a formula spelling
  it relatively. `--format json` carries it as `named_formula`, beside the source rather than
  in place of it.
- `input_text` — `grind sheet get --input`, which prints what an editor would show for the cell:
  the text that, given back to `grind sheet set`, leaves it exactly as it is
- `value_text` — `grind sheet get --value`, a formula's calculated, formatted result rather than
  its source — what "Copy Value" puts on the clipboard
- `style_at` — `grind sheet style <cell> --show`, which prints the cell's styling under ODF's own
  attribute names. The read half of the read-merge-write a bold button is, since `set_style`
  replaces rather than merges.
- `format_at` — `grind sheet format <cell> --show`, printing the flags that would recreate the
  format and whether they can (`preset`) — a document may hold one this vocabulary cannot
  build.
- `col_widths` — `grind sheet width <columns>` with no length, printing one `A<TAB>2.258cm` line per
  sized column. A column the document never sized prints nothing, because ODF's own answer
  there is "whatever the application's default is".
- `row_heights` — `grind sheet height <rows>` with no length, the same shape
- `hidden_cols` — `grind sheet hide` with no track, which lists every column and row hidden by
  hand across every sheet
- `manually_hidden_rows` — the same listing's rows
- `formula_count` — `grind info`
- `sheet_count` — `grind info`
- `sheet_name` — `grind info`, and any sheet-qualified address
- `sheet_hidden` — `grind info`, which marks a hidden sheet `hidden`
- `frozen` — `grind info`, which says how many rows and columns a sheet freezes
- `first_row_is_header` — not exposed: a UI hint telling windows when scrolling past row 1 can
  offer to freeze it; `grind sheet freeze` already freezes any row
- `text_completion` — not exposed: a UI hint while typing into a cell; command-line input is
  already complete when `grind sheet set` receives it
- `set_sheet_hidden` — `grind sheet hide-sheet <sheet>`, and `--unhide`
- `set_frozen` — `grind sheet freeze <cell>`, where `A1` freezes nothing
- `set_print_ranges` — `grind sheet print-range <range>…`, and `--clear <sheet>`; with no range it
  lists them
- `set_repeated_rows` — `grind sheet print-repeat 1:2`, and `--clear <sheet>`; with neither it lists
  what repeats
- `set_repeated_cols` — `grind sheet print-repeat A:B`, the same verb
- `first_shown_sheet` — `grind info` lists every sheet with its hidden mark, which is the whole
  answer: the first unmarked one is where a window opens
- `used_extent` — `grind info`, and `grind sheet view` with no range
- `rows_in_use` — not exposed: which rows printing has to read, so that a sheet with one cell a
  million rows down prints at once; `grind sheet view` prints the rows themselves
- `names` — `grind info`, and `grind sheet name <name>` for one
- `locale` — `grind sheet locale <file>` with no tag, which prints the document's locale or
  `none`; also `grind info`'s `locale` line and the `locale` field of every JSON document report,
  absent when the document states none
- `measured_rows` — `grind sheet project`'s `measured=#true` on a `row`
- `default_font_pt` — `grind sheet project`'s `font-size` node, present when it is not 10pt;
  `grind sheet fit` measures by it
- `display_number` — not exposed: a spelling rather than a capability. It is
  `numfmt::spell_number` in the document's locale, for a number that is in no cell — a shell's
  status-bar sum. The CLI's one number in no cell is `grind sheet eval`'s, which prints a value
  the way a script reads one, ISO whatever the document says, as `grind sheet get` does; the
  document's own spelling of a number is what `grind sheet get --value` already prints for any
  cell with no format
- `lint` — `grind sheet lint`, and `grind lint` at the suite level, which reads the kind out of
  the file. `doc/dsl.md` §4.3's rules over one document: a cached value that disagrees with its
  formula, a formula naming a sheet that is gone or reading a cell that is empty, an off-palette
  colour (`--hints`, off by default) and anything a `.grind` of the document would not carry.
  `--rules` lists them, `--off <rule>` silences one, and an *error*-severity finding exits
  non-zero so CI can gate on it. Nothing is written — linting a file leaves its bytes exactly as
  they were, the same promise view modes make. With spelling on (`spelling.spreadsheet`), a
  misspelt word in a text cell too
- `set_lexicon` — `grind sheet spell`, which attaches `grind_spell`'s dictionary for the
  document's language (`doc/spelling.md`; `--language` names one), and `grind sheet lint`, which
  attaches the one the setting `spelling.spreadsheet` names — or none, once it says `off`
- `spelling_language` — `grind sheet spell`, which prints the language it checks in, and why, on
  stderr
- `misspellings` — `grind sheet spell [range] [--sheet NAME]`, one `Sheet1.B4<TAB>offset<TAB>word` line per
  misspelt word in a text cell, and `grind sheet lint`'s `misspelt` rule
- `suggest` — `grind sheet spell --suggest`, a fourth column with what each word might have been
- `correct` — `grind sheet correct <cell> <word> <with> [--at N]`, one undo step; the cell stays
  text and keeps its look
- `calculations` — `grind sheet calculations`, one line per calculated cell (address, formula,
  result, the functions it calls) plus a tally of which functions the document uses.
  `--filter` narrows it by sheet, address, formula text or function name, through
  `Calculation::matches` — the same rule the GTK shell's search box uses, so the two cannot
  disagree about what a search finds.

## Not reachable, and why

- `new` — not exposed: constructing an `App` is what every subcommand does before anything
  else. `grind sheet new` writes an empty document, which is the user-visible half.
- `set_observer` — not exposed: the core pushes changes to shells that stay running
  (`doc/plan.md` rule 3). A CLI process exits before a notification could matter, and there
  is no user-facing behaviour behind it.
- `defer_recalc` — not exposed: it exists so a shell can do the recalculation an edit owes on
  a worker thread instead of inside the edit. A CLI process has no UI thread to keep alive and
  recalculates in one go.
- `take_recalc_owed` — not exposed: `defer_recalc`'s other half, asking whether one is owed.
- `recalc_in_place` — not exposed: it is `grind sheet recalc` computed under a read lock, with
  a progress callback and a refusal to write over a document that moved meanwhile. The user-visible
  half is `recalc`, which a process with nobody else writing does not need the difference of.
- `recalc_in_turns` — not exposed: the same for the browser, whose one thread also draws. It stops
  every 40 ms.
- `enter_after` — not exposed: `enter`, kept until the recalculation in turns is done.
- `settle` — not exposed: finishes that recalculation at once, for the browser to save.
- `open_document` — not exposed: `open_bytes` with the slow half (`read_bytes`) already done,
  so a shell can run that on a worker thread. Every subcommand's open is the one-call form.

- `lint_apart` — not exposed: `lint` from a copy, for a shell to run on a worker thread.

## Beyond `App`

Reachable from the CLI, but not `App` methods, so the test does not track them:

- `grind sheet import` — `grind_xlsx::import_file` plus `grind_sheet::write_file`
  (`doc/xlsx-import.md`). Deliberately **not** an `App` method and deliberately not an
  `open_*` path: an import is a **file-to-file translation** producing a new ODF document,
  not an edit to one that is open, and every other command then operates on the result. That
  is also why `grind sheet view book.xlsx` does not exist — one read path per format, chosen
  explicitly. Compiled out with the `xlsx` feature, so a build without it advertises no
  command it would only apologise for.

- `grind sheet fmt` — `formula::parse` plus the AST's `Display`; `--display` / `--from-display`
  are `formula::display`, checked against the whole corpus by loop B's third half.
  `--friendly` is `formula::friendly::explain` — a read-only, multi-line, aliased,
  parameter-labelled rendering; it never parses back, so it is not a fourth spelling of the
  formula, only an explanation of one. `--friendly --inline` is
  `formula::friendly::explain_inline`, the same rendering never unfolded, which is what the
  GTK shell's formula bar shows in place of a stored formula.
- `core::a1` — addressing, the only 0↔1 conversion in the workspace. Free functions, used
  by every shell and by every command that takes an address.
- `grind sheet functions` — `formula::funcs::implemented()`, already gated against
  `doc/small-group.md` by its own test; `--long` adds `formula::funcs::catalog()`, the
  spec's own signature and summary for each, which is what a GUI's autocomplete offers, plus
  `formula::friendly::signature` and `formula::funcs::category` for a help browser's friendly
  signature — the aliased name and one plain-English label per parameter, the same names the
  GTK shell's signature hint reads in — and its grouping
