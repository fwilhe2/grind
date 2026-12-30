<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The GTK spreadsheet shell

The design of `ui_sheet_gtk/` and the rules it is held to. **Status: built**; "The gaps, written
down" is what it does not do. The worked example was
[fwilhe2/editor](https://github.com/fwilhe2/editor)'s GTK shell; where a spreadsheet diverges from
a text editor — a grid is not a `GtkTextView`, and formula entry is the whole game — the
divergence is designed here.

Three decisions taken up front:

- **Formulas display and are typed in A1 display form** — `=SUM(B2:B4)` on screen, ODF
  `of:=SUM([.B2:.B4])` in the file, converted losslessly by the same lexer trick
  `sheet/src/a1.rs` uses for addresses. The argument separator stays `;`.
- **Recalculation is automatic when safe**: an edit recalculates its dependents in the
  same undo step, unless doing so would spoil a cell (a value from a function this build
  lacks) — then the edit lands, the recalc is skipped, and a banner says why. The CLI's
  honesty with a GUI's liveness.
- **Column widths and row heights are in scope** — the model carries neither today, and a
  spreadsheet that renders every real document at uniform widths is not showing the
  document.

## The rules, applied to a GUI

The seven rules (`doc/plan.md` "Rules carried over from `editor`", `CONTRIBUTING.md`) bind
every line of this plan:

- The shell is a renderer and an event forwarder owning nothing. Selection, scroll and an
  in-progress edit are presentation state; everything else is a missing core capability.
- Reads go through `App::get_viewport`, bounded by `MAX_VIEWPORT_CELLS` (one whole column);
  there is no single-cell value getter. Undo/redo lives in the core. The core pushes, after a
  change and never after a refused one; the shell repaints from the observer, never a poll or
  timer.
- **Whatever the GUI can do, the CLI can do** — every capability below lands core-first,
  CLI in the same change, GUI last, and `cli/tests/parity.rs` fails the build otherwise.
- Every feature survives a LibreOffice round-trip (loop C), widths included.
- Nothing user-facing names LibreOffice (`CONTRIBUTING.md`): the file filters say
  "OpenDocument Spreadsheet".

Going straight to GTK (no TUI step) moves `editor` §3's step-3 obligation here: anything
this shell invents that a second shell would need — the 2-D scroll rule, the keymap shape,
the editing state machine, display-syntax conversion — is designed shell-agnostic from the
start: in the core, or in widget-free modules that unit-test with no display.

---

## Part I — core work first

Ten capabilities the GUI needs and the core lacks. All shell-agnostic (the wasm shell
needs every one); each lands with its CLI command, parity row, `sample-sheet.sh` line and tests
in one change.

### C1. Addressing moves into the core (`sheet/src/a1.rs`)

`cli/src/a1.rs` (bracket-wrap parse, `format`, `split_range`, `sheet_dot`,
`as_definition`, `is_single`, `resolve`) moves down; the CLI re-exports, zero logic left.
The rule restates as: **the only 0↔1 conversion in the workspace is `core::a1`, the one
module every shell uses.** Free functions — no parity rows; listed in cli-parity's
"Beyond `App`" section.

### C2. Display-form formulas (`sheet/src/formula/display.rs`)

- `to_display(canonical) -> Result<String>` — parse to AST, serialize with references
  bracketless: `[.B2]` → `B2`, `[$Data.$A$1]` → `$Data.$A$1`, `[.B:.B]` → `B:B`,
  `[.2:.2]` → `2:2`, quoted sheets stay quoted. An external-source reference stays
  bracketed — rare, unevaluated, honest. A flag on reference printing in `serialize.rs`,
  not a second serializer.
- `from_display(text) -> Result<String, DisplayError>` — a scanner (not a second parser)
  walks the text outside string literals, re-brackets reference-shaped runs, then runs the
  **existing** lexer + parser to validate and normalise. `DisplayError` carries the byte
  offset of the failure so an editor can place the caret. Disambiguation, in the module
  docs: identifier followed by `(` is a function (`LOG10(`); a bare identifier matching
  the cell pattern is a reference (`LOG10` bare is cell LOG-10 — Excel's exact collision
  and resolution), unambiguous against defined names **because `validate_name` already
  refuses cell-shaped names**; any other bare identifier is a name, untouched; bare
  `TRUE`/`FALSE` become `TRUE()`/`FALSE()`.
- `spans(text) -> Vec<(Range<usize>, TokenKind)>` — the same scanner exposed with **byte**
  ranges (Pango attribute indices are bytes), so the editor's syntax colorer and the
  committer are one code path and cannot disagree.

Tests: every corpus formula round-trips `canonical → to_display → from_display →
canonical` (loop B's harness gains a third half, same exclusion list), plus display-form
edge cases the other way. CLI: `sheet fmt --display` / `--from-display`.

### C3. `App::enter` — the typing rule, one undo step

What pressing Enter means, shared by every shell:

```rust
pub enum RecalcMode { No, Document }          // enum, not bool — dependents-only later
pub struct EnterOutcome { pub kind: Entered,  // Formula | Number | Bool | Text | Cleared
                          pub recalc: Option<Recalc> }
pub fn enter(&self, sheet: usize, pos: Pos, input: &str, recalc: RecalcMode)
    -> Result<EnterOutcome>
```

Leading `=` is a formula (canonical syntax; shells convert display form first), evaluated
and stored with its cached value. Leading `'` forces the rest as text — load-bearing, or
the strings `=x` and `123` are unenterable. Empty clears. Otherwise the literal rule
(number / TRUE / FALSE / text), moved from `cli::literal()` into the core so the CLI and
GUI cannot drift. An ISO 8601 date (`2026-01-31`, with a time after `T` or a space) or a clock
time (`12:30`) is a number, and a cell with no format of its own gets a date or time format in
the same undo step, so it shows as typed. A
number with `%` after it is its hundredth, in a per-cent format with the decimals typed. A
duration is a number of days, in a `0.## "days"` format: a number in the document's spelling and
a unit, with or without a space — `w`, `week(s)`, `d`, `day(s)`, `h`, `hour(s)`, `min`,
`minute(s)`, any case — several terms in a row (`2 days 4 hours`), or `half day`. Units with no
fixed length in days (`1 month`, `1 year`, `3 business days`) and other languages' words stay
text; `1:30` stays a clock time. A CSV field is read the same way unless the import is `--text`,
its number in the file's spelling. A CSV field keeps its own switch for dates (`--dates`).

A date is also read the way people write one (`sheet/src/day.rs`), and always becomes the ISO date
it stands for: with points the day first (`30.12.2026`), with slashes or hyphens whichever day there
is (`12/30/2026`, `30/12/2026`), the year first with any of the three. Where two days are possible
(`1/5/2026`) the document's language decides, the month first in a US document and in one with no
language, and `EnterOutcome::note` names the other day. In a paste the column decides, by any date in
it that only one order allows; a column whose dates contradict each other stays text. A year of two
digits stays text, and so does a whole number with more digits than a number keeps
(`12345678901234567890`): `App::entry_offer` is the date or the number either may have been meant as,
for a button beside the note, and `App::take_entry_offer` enters it.

`RecalcMode::Document`: inside the same lock, after the edit, run the existing
`recalculated()` walk — the same check `recalc` performs, single-sourced. `spoiled == 0`:
apply the updates and push **one** undo entry `Batch([recalc⁻¹, edit⁻¹])`, so Ctrl+Z
undoes the edit and its ripple together. `spoiled > 0`: **the edit still commits**, the
recalc is skipped, the report comes back in `EnterOutcome` — refusing would make a
document using unimplemented functions read-only, which is worse than stale. A cell counts as
spoiled only when it held a value this build could not have calculated before the edit either:
an error the edit itself brings, such as a divisor typed as 0, is the answer, and everything
else is calculated with it.

CLI: `sheet set` gains `--recalc`; `--text` maps to the `'` rule.

### C4. Formula preview — `App::preview`

`preview(sheet, pos, formula) -> Result<CellValue>`: read lock, `Engine::new(&doc).eval`,
`to_cell` — `set_formula`'s three lines minus the write. Powers the live result chip and
the status-bar aggregates. **Contract test: `preview` takes only a read lock, fires no
observer, creates no undo entry** — the shell's threading leans on all three. CLI:
`sheet eval <file> <address> '<formula>'`.

### C5. Range clear

Delete over a selection is one undo step. `clear_range(sheet, start, end) ->
Result<usize>` — `set_format`'s shape: bounded rectangle, one `Action::Batch`, skips
already-empty cells, clears formulas too. CLI: `sheet clear book.ods B2:D40`.

### C6. Range enter — clipboard's core half

`enter_range(sheet, anchor, rows: &[Vec<String>], recalc) -> Result<EnterOutcome>` — each
cell through C3's interpretation, everything plus the optional recalc in one Batch,
bounded like `set_format`. CLI: `sheet paste book.ods B2 -` (TSV on stdin).

### C7. Style and format getters

`style_at(sheet, pos)` and `format_at(sheet, pos)`. The data is one line from exposure
(`Sheet::style/format` exist; `set_style`'s docs already promise a read-first flow whose
call does not exist). GUI: bold-toggle read-merge-write, format-picker state. CLI:
`--show` on `sheet style` / `sheet format`.

### C8. Viewport carries styling

`Viewport` gains `styles: Vec<Option<CellStyle>>` + `style(row, col)`. One clone per
visible styled cell — viewport-sized, bounded (ponytail: intern when a profile says so).
Formats are not added: rendering needs the text, already carried; the picker uses
`format_at`.

### C9. Function catalog — `funcs::catalog()`

```rust
pub struct FuncInfo { pub name: &'static str, pub signature: &'static str,
                      pub brief: &'static str, pub section: &'static str }
pub fn catalog() -> &'static [FuncInfo]   // one entry per implemented function
```

Signatures (argument names, `;`-separated — the hint UI splits on them) and one-line
briefs written from ODF 1.4 Part 4, each citing its § — the spec is the normative source,
so the clean room is not at risk. Tests: `catalog()` names exactly `implemented()`;
sections agree with `doc/small-group.md` (that parser exists in `funcs/mod.rs` tests).
Arity enforcement stays inline where it is; the catalog documents, it does not enforce.
CLI: `sheet functions --long`.

### C10. Column widths and row heights — the big one, its own milestone

- **Model**: `Sheet` gains `col_widths: BTreeMap<u32, String>` / `row_heights` — ODF's
  verbatim length strings (`"2.258cm"`), per the `style.rs` philosophy. One parser in one
  place: `style::length_mm(&str) -> Option<f64>` for renderers and loop C. Repeat runs
  store one entry per distinct width up to the used extent plus a bounded margin — a
  trailing `number-columns-repeated="16384"` must not become 16k entries.
- **Reader**: widen the style filter to keep `table-column`/`table-row` families, taking
  only `style:column-width`/`style:row-height`; read the declarations' `table:style-name`.
  `style:use-optimal-row-height` kept as `Sheet::row_measured`, a height the content may
  outgrow; `style:use-optimal-column-width` dropped.
- **Writer**: pool distinct widths into `co{i}`/`ro{i}` automatic styles, emit
  `table:style-name` with repeats. R6: a width change sets `edits.only_values = false` —
  regenerate; splicing column elements is a later refinement.
- **Loop C**: a `widths` case, compared numerically in mm with tolerance — LibreOffice
  re-quantises lengths, like borders (doc/ods-format.md §5.4).
- **Actions/App/CLI**: `Action::SetColWidth`/`SetRowHeight`; `App::set_col_width`,
  `set_row_height`, `col_widths(sheet, Range<u32>)` + rows twin for the renderer.
  `sheet width book.ods B 2.5cm`, `sheet height book.ods 3 14pt`, `--show`.

Deliberately **not** added: a core "jump to data edge" helper for Ctrl+arrows — the shell
scans viewport-sized chunks against `used_extent`, which exists. ponytail: hoist into the
core when a second shell wants it.

---

## Part II — the shell (`ui_sheet_gtk/`, crate `grind-sheet-gtk`, binary `grind-sheet-gtk`)

Dependencies: `grind-sheet`, `libadwaita` (gtk4 reached as `libadwaita::gtk` so the two
cannot drift), `async-channel`. Imperative UI — no `.ui` files, no GResource. Pins chosen
at implementation against the ubuntu-24.04 runtime (libadwaita 1.5 baseline; the ≥1.6
accent API gets a CSS fallback). Files, each single-purpose:

| file | role | headless tests |
|---|---|---|
| `src/main.rs` | app, window, dialogs, wiring | no |
| `src/grid.rs` | the grid widget: subclass, snapshot, scrollable, editor child | no |
| `src/geom.rs` | **pure** pixel arithmetic: `cell_rect`, `hit`, `visible_range`, width prefix sums | **yes** |
| `src/keymap.rs` | **pure** key+mode → action mapping | **yes** |
| `src/state.rs` | **pure** edit-session state machine (modes, pending ref, outcomes) | **yes** |
| `src/formula_ux.rs` | autocomplete popover, signature hints, coloring wiring | no |
| `src/chrome.rs` | header bar, formula bar, sheet tabs, status bar, banners | no |
| `src/theme.rs` | palette derivation (light/dark/accent) | partly |

### Window chrome — the HIG mapping

- `adw::ApplicationWindow` + `adw::ToolbarView`; `adw::HeaderBar` with `adw::WindowTitle`
  (document name, unsaved indicator), an Open button, undo/redo symbolic buttons, primary
  menu: New · Open · Save As… · Recalculate Now (F9) · Keyboard Shortcuts · About. Ctrl+S
  saves + "Saved" toast (`adw::ToastOverlay`) — `editor`'s shape.
- **Formula bar row**: name box (narrow `gtk::Entry`; typing an address or defined name
  navigates, resolved through `core::a1` — the same lookup as everywhere; typing anything
  else *defines* it over the selection, via `App::set_name`, and the core's own refusal is
  the toast) · formula entry (hexpand) · ✓/✗ buttons visible only while editing.
- **Sheet tab strip** (bottom, the start of the one bottom bar it shares with the status
  readout — see "The UX pass" below): linked toggle buttons + `+`; double-click / context menu
  rename popover; Delete is **immediate, with an undo toast** ("Deleted 'Q3 Actuals' —
  Undo") — the HIG undo-toast pattern, exactly what the sheet-carrying inverse was built
  for. Plain buttons, not `adw::TabBar` — wrong tool.
- **Status bar** (the end of that same bar, right-aligned and dimmed; silent for one cell,
  whose address the name box already shows): Sum · Count · Average of the selection via `App::preview` with generated
  formulas — `SUM`, **`COUNTA`** (a status bar's Count is non-empty, not numeric),
  `AVERAGE`; Sum/Average hidden when COUNTA is 0. Ranges clamped to `used_extent` first —
  whole-column selections must not walk a million rows. Debounced 100 ms, off-main,
  generation-counted.
- **Banners** (`adw::Banner`): after an edit that could not auto-recalc — "N formulas use
  functions this build doesn't have — recalculating would replace their saved values",
  with *Recalculate Anyway* (spoilage toasted with an Undo button); after open, if a
  background `stale()` walk finds disagreement — "Formulas are out of date" +
  *Recalculate*.
- **Dialogs**: `gtk::FileDialog` open/save-as (filters "OpenDocument Spreadsheet" `*.ods`,
  "Flat OpenDocument Spreadsheet" `*.fods`); close-request → `adw::AlertDialog`
  Save/Discard/Cancel, Save suggested and default, Discard destructive, a failed save
  cancels the close, with `editor`'s `closing` latch; `adw::AboutDialog`. App ID
  `io.github.fwilhe2.Sheet`. File on argv, consumed before
  `application.run_with_args::<&str>(&[])` (`editor`'s trick); no file → "Untitled",
  Save As.

### The grid widget (`grid.rs` + `geom.rs`)

A custom `gtk::Widget` subclass implementing `gtk::Scrollable`, inside a
`gtk::ScrolledWindow`, drawing everything in `snapshot()`. Not `GtkColumnView`: that is
row-oriented, wants to own a model (rule 1's trap in a nastier form), has no rectangular
selection, and does not virtualise 16384 columns.

- **Subclass shape**: the four Scrollable properties via `glib::Properties`
  `override_interface` (manual `ParamSpecOverride::for_interface` as fallback);
  `class_init` sets `set_css_name("sheetgrid")` and
  `set_accessible_role(gtk::AccessibleRole::Grid)`. Vfuncs: `measure` → `(0,0,-1,-1)`;
  `size_allocate` → reconfigure adjustment page sizes + allocate the editor child over the
  active cell; `snapshot` → all drawing.
- **Adjustments in pixel units** (f64 is exact far past 25M px). `upper` is **not** the
  full million-row extent: `max(used extent + one screenful, value + page_size)`, growing
  as navigation moves past it — otherwise the thumb is unusable and one click teleports
  to row 800,000. `step_increment = 3 × row_height` (wheel notch); one `configure()` per
  change under an `updating_adjustments` guard; `value-changed` → `queue_draw`
  (+ `queue_allocate` iff the editor child is visible). No custom scroll controller —
  ScrolledWindow's kinetic handling drives the adjustments.
- **Damage**: GTK4 has no partial invalidation; `queue_draw` redraws the widget, and the
  cost is bounded by visible cells (~1000 worst case). The performance lever is the
  **Pango layout cache**: `(row, col) → (text, style key, Layout)`, built with
  `create_pango_layout` (inherits font/scale/direction), kept across scroll frames,
  cleared on observer tick and `css_changed`, pruned to visible ± 1 screen.
- **Drawing order**, one pass: clip to content → base bg → per-cell style bg → selection
  fill (accent at ~0.12 α, active cell excluded) → grid lines (1-px rects) → per-cell
  clipped `append_layout` → active-cell 2-px accent border → reference outlines (editing
  only, same palette as the token coloring) → pop → headers and corner last, so scrolled
  content never bleeds over them.
- **Headers live inside the widget**, not as siblings: scroll sync is free, hit testing is
  one pure function, and frozen panes are more clip regions drawing the same passes
  (`GridGeom::panes`: up to four, each with its own rows, columns and scroll, the frozen
  axes not scrolling) — sibling widgets would force the 2×2 shared-scroll matrix this
  design exists to avoid. At a scroll of 0 a frozen sheet draws exactly as an unfrozen
  one; scrolling slides the other tracks under the frozen ones, and a frozen cell's
  overflow goes with them. Cost: the scrollbar track spans the header band;
  LibreOffice has the same artifact.
- **`geom.rs` is pure**: `GridGeom { header_w/h, scroll_x/y, row_height, col_widths }`,
  `ColWidths::Uniform(f64)` now and a prefix-sum vec at the widths milestone — isolating
  that enum is the entire cost of variable widths later. `hit(x,y)` returns
  Cell/RowHeader/ColHeader/Corner/ColEdge/RowEdge (4-px edge tolerance, for resize).
  Unit-tested headless.
- **Overflow/`###`**: the viewport is fetched with a ~10-column horizontal margin so
  off-screen overflow anchors still paint and neighbour-emptiness is known. Per visible
  row, one scan finds each cell's next non-empty neighbour; text overflows into empty
  neighbours, clipped at the first occupied cell — spreadsheets clip, they don't
  ellipsize; a too-narrow number draws one shared cached `"##########"` layout clipped to
  the cell. Numbers right, text left, bool/error centred, unless `CellStyle` says
  otherwise.
- **Hashes are the last resort.** Two things kept a number whole that LibreOffice showed
  whole. A document's lengths are drawn at the scale its text is: ten-point text is drawn in
  the widget's font size, so a millimetre is `96/25.4 × size/10` pixels
  (`Metrics::px_per_mm`), and a column fitted to its numbers elsewhere is not a tenth short
  here. And a number gives up its padding before it gives up being read
  (`look::number_pad`): six pixels either side normally, down to one when that is what makes
  it fit. The macOS and browser grids scale and squeeze the same way; `grind build` and
  `grind sheet fit` measure in Liberation Sans and add a quarter, for the faces wider than it.

### Selection and keys (`keymap.rs`)

Selection is presentation state: `anchor: Pos` + `active: Pos`, plus header variants.
The keymap is `editor`'s pattern, mode-aware and pure: `action_for(key, mods, mode)`,
`gtk::EventControllerKey` on the window in Capture phase, and **`Propagation::Proceed`
for every key the keymap does not own** — that is what keeps the editor child's IME
working untouched. A Ctrl-modified key never also inserts its character, with the test.

Ready mode: arrows/Home/End/PgUp/PgDn; Ctrl+arrows jump to data edges (viewport-chunk
scans); Shift extends; Ctrl+A selects the used range; a printable char starts Enter mode
seeded with it; F2/double-click starts Edit mode; Delete → `clear_range`; Ctrl+Z /
Ctrl+Shift+Z (Ctrl+Y accepted); Ctrl+S/O/N; Ctrl+B/I via `style_at` read-merge-write;
F9 recalculates. All in the shortcuts dialog.

### Editing — one session, two views

An *edit session* owns the text, in display form throughout. The in-cell editor is a
`gtk::Text` **internal child of the grid** (allocated over the active cell, grown to the
text's natural width, capped at the viewport edge — not a `GtkOverlay`, whose
widget-relative positioning re-derives scroll math every frame); the formula bar is a
`gtk::Entry`. Both are `GtkEditable` over **one shared `gtk::EntryBuffer`** — content
syncs for free; caret and selection stay per-widget, which is precisely the familiar
behaviour (only the focused editor shows a caret). A custom-drawn editor is rejected
outright: `gtk::Text` provides IME (preedit, dead keys, CJK, Compose), caret, selection
and clipboard free, and hand-rolling `GtkIMContext` is the classic way to ship broken
input.

Commit: `from_display` → `App::enter(…, RecalcMode::Document)` → move (Enter down, Tab
right, Shift reversed; **Tab-column memory** — Enter after a run of Tabs returns to the
first Tab's column, one remembered integer, disproportionately loved). Esc cancels;
nothing touches the core. A formula that will not parse does not commit: inline error at
`DisplayError`'s byte offset, HIG error feedback, and an explicit "keep as text"
affordance (the `'` rule) — never silent mangling.

### Formula UX — the centerpiece (`state.rs` + `formula_ux.rs`)

- **Modes**, Excel's by name: *Ready → Enter | Edit*, with *Point* while the caret is
  **ref-eligible** — a pure predicate over `(text, caret)`: text starts `=` and the last
  non-space char before the caret is `= ( ; + - * / ^ & < > :`, or the caret sits in the
  current pending span. The predicate, not the mode enum, decides arrow behaviour; it
  lives in `state.rs` under a table of unit tests.
- **Transitions**, the load-bearing ones: Enter mode + arrow, ref-eligible → insert a
  pending reference, enter Point; Enter mode + arrow otherwise → commit-and-move; Edit
  mode + arrow → caret moves, never points (F2 toggles Enter↔Edit); Point +
  arrow/Shift+arrow → move/extend the pending reference, **replacing its span** in the
  buffer; grid click/drag while ref-eligible → set/extend pending (another sheet inserts
  the qualified form); typing finalises the pending span and, after an
  operator/`;`/`(`, is immediately ref-eligible again; **F4** cycles `$`-absoluteness of
  the pending ref or the ref token under the caret (found via `display::spans`).
- **Mechanism**: `Pending { span: Range<usize> /*bytes*/, anchor, active, sheet }`; every
  Point event renders the display ref and replaces `span` via `GtkEditable`
  delete/insert under an `applying_effect` guard. `state.rs` is pure —
  `on_key(mode, pending, text, caret, key, mods) -> Outcome`
  (`Passthrough | ReplaceRange | Commit{dir} | Cancel | BeginEdit{seed} |
  MoveSelection(dir) | …`); the GTK layer applies outcomes and returns
  `Propagation::Stop` only for non-Passthrough. Tested against plain strings.
- **Reference coloring**: on buffer change (guarded), `display::spans` → one
  `pango::AttrList` (byte indices align by construction), foreground per distinct
  reference from an 8-color theme-aware palette, set on both widgets
  (`Entry::set_attributes`, `Text`'s `attributes` property); the grid draws matching 2-px
  outlines, the pending ref emphasised. *Verify `gtk::Text` attribute rendering on day
  one of that milestone; the fallback if broken — color the formula bar only, keep the
  grid outlines — loses little.*
- **Autocomplete**: an identifier prefix after `=`/`(`/`;`/operator filters
  `funcs::catalog()` into a popover (name + brief), defined names below functions;
  Tab/Enter inserts `NAME(`.
- **Signature hint**: inside a call, a hint label shows the catalog signature with the
  current argument bold — argument index = `;` count at the caret's paren depth, a
  ~30-line pure function beside the state machine's tests.
- **Both of those pure functions now live in the core** — `grind_sheet::formula::assist`,
  holding `prefix_at`, `call_at`, `candidates` and `signature_parts`. They were written
  here and moved the day the Windows shell wanted the same four answers (`doc/windows-shell.md`
  W9): a second hand-written backwards scan over parentheses and string literals is how two
  windows come to disagree about which argument the caret is in. `state::call_at` and
  `formula_ux::{prefix_at, candidates}` are re-exports of it, so nothing in this window
  changed name; what is left in `formula_ux.rs` is the Pango markup and the popover, which
  are this toolkit's and no one else's.
- **Live preview**: debounced 150 ms (`timeout_add_local_once`, previous source
  cancelled), `App::preview` on a worker, generation-counted so stale results drop; the
  would-be result — errors included, which is half the value — in a chip at the formula
  bar's end.

### Formatting UI

A compact format strip mapping 1:1 onto the core vocabulary and nothing else: bold /
italic, text and background color, alignment, wrap (`set_style`, read-merge-write via
`style_at`); a number-format menu of exactly `numfmt::preset`'s kinds + decimals +
grouping + currency symbol + locale — the same parameters `sheet format` takes, so CLI-
and GUI-formatted documents are identical by construction. Selection-sized, one undo
step, bounded by `MAX_EDITED_CELLS` like the CLI.

### Recalculation policy

Every commit runs `enter(…, RecalcMode::Document)`. `spoiled > 0` → the edit lands, the
recalc is skipped, the banner explains, once per document. Manual recalc (banner button,
F9) always runs; if it spoils, a toast with an Undo button. Opening kicks a background
`stale()`; disagreement shows the gentler banner. Nothing is silently destroyed; the
common case — Small-Group-only documents — feels live.

### Threading

- Main thread: everything interactive (`get_viewport`, `enter`, undo/redo, sheet ops —
  all brief-lock).
- Worker `std::thread` with `Arc<App>`: open, save, `recalc`, `stale`, `preview`. One
  `async_channel::unbounded::<Msg>()` drained by one `glib::spawn_future_local` loop with
  a drain-to-coalesce inner loop — `editor`'s bridge verbatim: N observer ticks, one
  refetch, one `queue_draw`. The `Observer` impl just `try_send`s; handling defers to the
  next main-loop iteration, so nothing re-enters `App` during a mutation.
- **Write-lock starvation is the real hazard**: a background `recalc` holding the write
  lock blocks even `get_viewport`. Mitigation — ponytail, ceiling named: a `busy` flag
  while a background write runs; paint from the cached `Viewport`, queue no edits
  (header-bar spinner, "Calculating…"), skip preview/stale meanwhile. The upgrade is
  core-side snapshotting, not shell cleverness.
- Saves are explicit (Ctrl+S, close-confirm); R6 keeps them small-diffed. Autosave is not
  this window's: it is the macOS shell's alone, by platform convention (`doc/macos-shell.md`
  decision 5, `doc/not-doing.md` §3).

### Theme, accessibility

The palette is resolved in one place (`theme.rs`): fg via `widget.color()`; accent via
`adw::StyleManager` (≥1.6) with an `@accent_bg_color` CSS fallback on 1.5; named colors
via `style_context().lookup_color` — deprecated without replacement, used and noted.
Recomputed on `css_changed` / `notify::dark` / `notify::accent-color` → clear the layout
cache, redraw. The reference palette is checked in light, dark and high-contrast. Never a
hardcoded RGBA.

**A document's own colours meet the theme in `theme::ink`**, and nothing it decides is written.
Text with no colour of its own is ODF's *automatic*: the theme's ink, unless the document's own
fill makes that unreadable, and then black or white — white theme text on the silver heading row
a table format gives a document was the dark-mode bug that made this a rule. A colour the
document chose, drawn on the theme's own ground in a dark theme, is lifted along its own hue until
it reads (navy chosen for white paper is invisible on a dark sheet; a lighter navy is still the
document's navy). A colour on a fill the document chose, or anything in a light theme, is the
document's decision about its own paper and is drawn as it is. The arithmetic is
`grind_core::color`, shared with the Windows shell's theme, and a test sweeps the palette in both
schemes.

**A screen reader can explore the grid** (`explore.rs`). It is drawn, so GTK knows of no cells, and the widget
answers GTK's `Accessible` questions itself: its first child is the first column heading, then come row by row the
row's heading and its cells, those in view only, and after them the widget's real children. Which parts there are
and what each says is `grind_sheet::place::Scene`'s, the same as on Windows.

- An object is made for a part when something asks for it, kept while it is in view, and told what it says now
  before the next frame. Without a screen reader none is made.
- GTK gives AT-SPI no table interface, so a cell cannot name its headings. Its name is the whole sentence
  instead: "B2, Amount, 42".
- Every move of the active cell is also announced, with the column's or row's heading when it went to another.
- `.github/scripts/gtk-a11y.py` reads it back over AT-SPI in CI: names, places, the keyboard's cell, and that it all
  follows typing and scrolling. It found that Page Down past the cells in use left the active cell out of the window.

---

## Four surfaces — normative for this window's chrome

**A replacement is being built** from `doc/native-chrome.md`, each platform's chrome after its own
best apps; this section describes what is built.

The mode-switched tool row above lasted exactly as long as it took to add three more features,
which is the observation this section exists to answer: **more features kept becoming more
buttons.** The switch was the right instinct and it delayed the problem rather than solving it.

### What was actually wrong

The three pages were three *different kinds of control* wearing one presentation:

| Page | What it really was | Does it grow? |
|---|---|---|
| Format | A **property inspector** — every control a two-way binding to `CellStyle` / `numfmt::Format` on the selection | No: those are closed vocabularies |
| View | **View state** — `doc/view-modes.md`'s readings, which write nothing at all | No: there are three readings and a zoom |
| Calculate | A **list of verbs**, and the only page with no membership rule | Without bound |

*Filter* and *Copy Value* are not calculations; they were on that page because it was the page
things went. And since **every new feature is a verb**, every new feature landed there. The
toolbar was not growing because nobody was watching it. It was growing because verbs had
nowhere else to go, and one of the three tabs had an admission test that could not refuse
anything.

So the fix is not a fourth page, a smaller icon or a stricter reviewer. It is to give verbs a
home that is *supposed* to grow, and to give every other surface an admission test that closes it.

### The rule

Four surfaces. Each has a test that says what may go in it, and only one of them grows.

| Surface | A control belongs here when… | Grows with features? |
|---|---|---|
| **Header bar** | it is about the document as a whole, or about the window | **No** — six slots, and they are spoken for |
| **Format bar** (`chrome::format_bar`) | it **reads *and* writes** a property of the selection | No — bounded by `CellStyle` + `Format`, and the data bars behind the cells |
| **Context menus** (cells, sheet tab, column/row header, chart) | it acts on the thing under the pointer | Slowly, bounded by what the thing *is* |
| **Command palette** (`palette.rs`) + the menus | anything else | **Yes. This is the growth valve** |

Stated as one sentence, which is the sentence to hold this window to:

> **A new feature is a verb. A verb gets a row in a table. It does not get a button.**

### Where everything went

- **Header bar**: Open · Undo/Redo · | · Scratch Calculator · Find a Command (Ctrl+K) · View ·
  Details · ☰. The *Chart* button left it — inserting a chart is a verb about a selection, so it is in the
  cell menu and the palette. The calculator came in by the author's call: it is about the window,
  not the document or the selection, and a tape is wanted before there is anything to select.
  Nothing else is added to this bar.
- **Format bar**: exactly the old Format page, unwrapped from the stack. It is now the window's
  only toolbar and its membership rule is the whole reason it can stay visible. In a scroller,
  so a narrow window still fits; below 640sp it moves to the bottom bar (`narrow_layout`).
- **Utility pane** (`utility.rs`, `doc/native-chrome.md` §4.3): `grind_sheet::inspect`'s
  subject and facts as boxed lists, read-only, in a trailing `AdwOverlaySplitView` that overlays
  the grid below 640sp. Off at first; the header bar's *Details* toggle, the palette's
  *Details* and Alt+Return, the HIG's key for an item's properties, open it. It says what is selected and sets nothing, so it adds no surface a verb
  could land on.
- **View menu** (`chrome::view_menu`): the zoom group as a custom child, Fit Content, and the
  three readings plus Friendly Formulas as check items over their stateful actions. A menu
  rather than a row of toggles because none of it is about the selection; the check marks are
  the actions' own state, so there is nothing to keep in step.
- **Header context menu** (`grid::header_menu_model`): insert on either side, delete, hide, show
  and fit, a column's sorting, the clipboard — over the header pressed, or every selected one when
  it is among them. The ▾ drawn on the hovered and the active header opens the same menu: a row
  number gives no hint that it can be right-clicked, and the surfaces above leave no button for
  *Insert*.
- **Cell context menu** (`grid::cell_menu_model`): Cut · Copy · Copy Value · Paste — Clear
  Contents · Fill Down · Fill Right — Name This Range… · Filter Rows · Format as Table… · Insert
  Chart…. This window had no context menu on its *content* at all, which was a plain HIG gap,
  and it is where the Calculate page's selection verbs always belonged. A right-click outside
  the selection moves the selection there first; a right-click during an edit stores it,
  exactly as a left-click elsewhere does.
  **Format as Table…** (`Ui::format_table_dialog`, `App::format_table`) is a one-shot composite
  over the range — an autofilter, alternating row shading, an optional totals row whose
  aggregate is a dropdown (None first, then `TotalsFunction::ALL` by its own labels, so this
  window cannot name one of them something the CLI does not) and a
  `table:named-expressions` entry, one undo step — not a persisted object: ODF has nothing like
  xlsx's `ListObject` to hold one as, so the dialog is only ever the *apply* step, the same way
  `Filter Rows` is. See `sheet/src/table_format.rs`.
- **Sheet tab context menu** (`chrome::tab_menu_model`): Rename… · Delete, on the tab, which is
  the only spelling that says *which* sheet.
- **Primary menu**: the four file verbs, the things done to a document as a whole
  (Find and Replace…, Recalculate, Check the Document, Find a Calculation…, Names…, Scratch
  Calculator, Document Settings…), and Find a Command ·
  Keyboard Shortcuts · About. **Nothing about the selection**, which is the HIG's own rule for
  a primary menu and the thing that finally sizes it.
- **Command palette**: Ctrl+K or Ctrl+Shift+P, the search button, or the menu. Type three
  letters, Enter. Ctrl+Shift+P is the word processor's key for it, where Ctrl+K is Insert Link, so
  one key opens it in both windows.
- **The tape** (`doc/calc.md`; `tape.rs`): *Scratch Calculator* in the header bar,
  the palette and the primary menu, or `grind-sheet-gtk --tape` (`--tape-from lines.txt` with a file's
  lines typed in, as `grind calc` replays one), opens an `adw::Dialog` centred over this
  window. The window keeps it, so closing it keeps the tape for the next time, and while it is
  open the window's Undo and Redo step the tape. One `adw::EntryRow` per line (its
  handle, its text to edit in place, its value, *Name…* and delete), an entry at the bottom for
  the next line, undo and redo in its header, a banner for a circle. Every line's text and the
  entry are coloured by `Tape::spans` (Pango attributes, which count bytes as the spans do), and a
  line under the entry shows `Tape::assist`'s offers: Tab takes one, the arrows choose, Escape
  puts them away. *Open as Spreadsheet*
  closes the dialog and puts the promoted tape into this window the way an import arrives: unsaved, with no path, and Save
  offering `tape.fods`. *Extract a Number into a Named Cell…* is the same operation on the active
  cell's formula, as a palette verb.

Four `win.` actions were added so the context menu had something to point at — `copy`, `cut`,
`paste`, `clear`, which the keyboard could already reach and no menu could. They deliberately
carry no accelerator: `keymap.rs` owns Ctrl+C/X/V and Delete inside the grid, and a second
binding for one key is how a shortcut ends up doing two things.

### Why this cannot rot

The palette is **a view over `main.rs`'s `actions()` table**, which is where a `win.` action,
its accelerator, its menu entries and its shortcuts-window row already came from. So the growth
rule is structural, not a habit: there is no way to add a verb to this window without it
appearing in the palette, because there is no second place to add one. `shortcuts()` lost its
private list of titles in the same change and reads that table too — a verb spelled one way in
the palette and another in the shortcuts window is a verb a reader has to learn twice.

`main.rs`'s `chrome_tests` are the ratchet, in the shape `cli/tests/parity.rs` established:

- every verb is in the palette, or is the one named exception (the palette cannot offer to open
  itself);
- every `win.` action named by **any** of the four menu models exists — which is why each menu
  is a function returning a `gio::Menu` rather than one built inline, and why `gio::Menu` being
  GIO rather than GTK matters: the walk needs no display. A menu item naming an action nobody
  declares is otherwise *silent*, drawn and greyed out as though the feature were merely
  unavailable;
- a verb lives in one menu, not two, with the one genuine exception listed rather than allowed
  by a rule (`win.names` means "name this range" from the cells and "manage the names" from the
  document menu);
- no two verbs share a name, and a reading is never also a plain verb — `add_action` would
  replace the stateful one with a plain one and the check marks would stop working.

`palette::rank` and `keys` are pure and tested with no display; the ranking itself is
`grind_core::search::score`, moved down from `ui_web/src/command.rs` so that the two shells with
a palette cannot rank the same query two ways. That is the only thing this window and the
browser one now share, and it is the right amount: the *vocabulary* stays per-shell, because
`ui_web`'s list is its own answer to having no menu bar at all (`doc/web-shell.md`). The GNOME
word processor compiles this same `palette.rs` with `#[path]` over its own table
(`doc/text-shell.md`, "Four surfaces"); `present` takes the window's name for
`grind_core::search::Lately`, so each remembers its own.

### What this is not, and the ribbon question

Two deliberate refusals, both recorded because they will look like omissions:

- **The palette is not a go-to box.** `grind-web`'s also jumps to an address, a sheet or a
  defined name, because a browser tab has nowhere else to put one. This window has the formula
  bar's name box, which is where a spreadsheet's user already looks, and two boxes that both
  take `B12` is one too many.
- **The palette is not a launcher for what a pointer wants.** Bold stays on the format bar
  because the format bar *shows whether the cell is bold*. The palette can only run it.

On the ribbon: the tab strip is gone, so the one element of this window that resembled that
design at all is no longer there — which settles the question by construction rather than by
argument, and is a nice side effect of fixing the real problem. The elements that are
distinctive to that design and were never copied, before or after: **contextual tabs that
appear and disappear with the selection** (chrome that moves under the pointer, and the HIG's
least favourite thing too), a large application button opening a file panel, galleries that
mutate the document on hover, and oversized multi-line tooltips. What replaced the strip is a
fixed property bar, plain popover menus, and a search box — the last of these having prior art
running from `M-x` and `:` through every editor since. None of this is a legal opinion; it is
the design rule, and the design rule is: diverge, rather than rely on anything having expired.

**An Excel workbook opens** (`doc/xlsx-import.md`, X6) from the Open dialog — *All Spreadsheets*, *OpenDocument Spreadsheet* and *Excel Workbook* filters — or the command line: the title is `budget.fods`, *Unsaved changes*, the report is a ten-second toast, and Ctrl+S opens Save As on `budget.fods`. Verified in the real window under Xvfb, edit and save included. It is not added to Recent: reopening it would import it again rather than open what was saved — sniffed from the bytes,
imported through `grind_xlsx::open`, and opened as a **new, unsaved ODF document with no path**
under `grind_xlsx::suggested_name` (`budget.xlsx` → `budget.fods`), with the report's one
sentence (`Report::summary`) shown. Having no path is the point: one way in and never out
(`doc/not-doing.md` §1), so nothing can write ODF over the workbook it came from. `grind-open`
decides it, the same in every shell, and the crate's `xlsx` feature compiles it out.

## The UX pass — one bottom bar, and nothing that misleads

A review from screenshots, light and dark, of what this window says at rest and while
editing. No capability moved and no surface's admission test changed; each item is a control
that said something untrue, or two controls saying the same thing.

* **One bottom bar where there were two** (`chrome::bottom_bar`): the sheet tabs at its start,
  the selection's arithmetic at its end. The status line's resting state was the active cell's
  address — which the name box above the grid was already showing — so it now says nothing for
  one cell and `B8:C11 · Sum … · Count … · Average …` for a range.
* **A filtered heading ends where its button begins.** It used to run under the button
  (`Budgete▾`, `% of Tot▾`); now the text is laid out in the room the button leaves, keeps its
  start when it does not fit rather than losing a letter at each end, and does not overflow past
  the button into the next cell.
* **A range has an edge**: a hairline in the accent round the whole selection, over the twelve
  per cent wash, so a filled table still shows where a fill or a paste will stop.
* **The editing buttons say what they do**: ✕ for Cancel, where an undo arrow stood beside the
  header bar's own Undo; and a formula that does not parse *yet* reads as *Not finished: expected
  ; or )* in the theme's warning colour, rather than `= expected `;` or `)`` in the place the
  answer goes.
* **The number menu shows only what applies.** Decimals and grouping are hidden, not greyed, for a
  format with neither; the locale for General; and no currency button is pressed on a cell that is
  not a currency — a pressed € over a General cell said it was in euros. The sample is captioned
  *Preview*, since without one it read as the popover's title.
* **The filter list orders numbers by value** — it listed `2,250.00 €` before `220.00 €`, by
  display text. The list is `grind_sheet::filter::offered` now, shared with the browser's
  dropdown; text is in the order a sort puts it (`doc/sort.md`).
* **`GTK_A11Y=none` aborted the window on its first click** (`theme::heard`, which `doc/text-shell.md`
  records for both shells).

**A number that does not fit is `###` whatever its alignment.** The grid already hashed a number
too wide for its cell, but decided by *alignment*: a centred or left-aligned number fell through
to the text path and was cut or spilled like a word. It is decided by the value now, and the
count is `grind_sheet::numfmt::overflow`, the rule every client draws (`doc/feature-matrix.md`
§5).

## The gaps, written down

**The code view is read-only** (`doc/dsl.md` §6), and is the one thing in this window that
arrived after M10. Ctrl+Shift+U, *Show the Source* in the View menu, or the palette:
the document's projection on the other page of a `gtk::Stack`, with the active cell's own line
marked and moving the cursor in it selecting the cell that line projects. A stack rather than a
paned split — §6.2 is right that a split is what a person eventually wants, and it is also a
second viewport to keep in step. Editing it is gated in §6.4.

**Check Document** — `grind lint`'s findings, as a list (`doc/dsl.md` §4.3). F8, the
primary menu, or the palette: a dialog of rows, each an icon, a message, the
address it is about and the rule id that said it — the id because that is the word
`grind sheet lint --off <rule>` takes, and a diagnostic nobody can name is one nobody can
silence. Activating a row selects the cell and closes; the *Hints* toggle is `--hints`, off by
default here as everywhere. A dialog rather than a docked panel for `Calculations`' reason: this
list is consulted, acted on and closed, and `lint.rs` says so. **Nothing about the rules is in
this shell** — a diagnostic arrives with its own address, and jumping to one is `a1`'s job.

**Merged cells** (2026-10-04) — drawn as one cell: the top-left cell's fill, borders and text
across the whole merge, no grid line through it (`geom::segments` cuts each line round it), and a
long label in a neighbour stops at one rather than running under it. The active cell's outline,
the in-cell editor and a click all take the merge whole; an arrow key steps over it
(`nav::through_merges`). *Merge Cells* and *Unmerge Cells* are in the palette and the cell menu.
A wrapped merge does not grow its rows (`measure_rows` skips it), which is LibreOffice's own
behaviour.

**Find and replace** — Ctrl+F, or Ctrl+H with the replace row already open (`find.rs`). A
`gtk::SearchBar` under the formula bar, the word processor's shape: it searches every sheet as
it is typed, "2 of 7", Enter and Shift+Enter walking the hits in reading order and wrapping,
Escape handing the keyboard back to the grid with the hit still selected. *Aa* and *Whole Cell*
are `--match-case` and `--whole-cell`. *Replace* changes the cell under the cursor and steps on;
*Replace All* is every sheet in one undo step, announced with an Undo toast. **Nothing about
matching is in this shell**: every question is `App::find` and every write `App::replace`, and
*Replace* is that same call narrowed to one cell by `Search::range` — which is why the core grew
a range rather than this file growing a second copy of "a replaced formula that will not parse
is left alone". It is none of the four surfaces below: it is transient, opened by a verb in the
table and gone again when it is done. Not built: marking *every* hit in the grid the way
`grind-tui` does (the grid has no layer for it yet), and replacing only inside a selection
(`--in` has it; the bar has no control for it).

Building it found a bug older than it: **the tab strip did not follow a jump to another
sheet.** `Grid::set_sheet` changes no document, so the observer that rebuilds the strip never
heard of it, and a lint finding or a calculation-explorer row on another sheet left the old tab
pressed. `chrome::Tabs` now listens to the grid's selection signal, which `set_sheet` fires.

It also carries the one bug this window has had since M10, written down because the shape of it
recurs: **a handler that runs because the cursor moved must not move the cursor.** Marking the
current line by placing the cursor on it made GTK deliver `notify::cursor-position` again — not
inside the call, so the "I am updating" latch never saw the re-entry — and the window stopped
answering. `code::mark` now applies the tag and nothing else, `code::go_to` is the half that
drives the view, and the handler is idempotent per line so any scheduling of the signal is safe.
`ui_text_gtk`'s widget test asserts that `mark` moves nothing.

Deferred by decision, not omission — each either has a not-doing.md row already or gets
one as its milestone lands: pointing at cells on *another* sheet (the qualified form is
written correctly, but switching sheets mid-edit is not wired) · a clipboard cell holding a
tab or a newline (they become
spaces, so the rectangle survives; the upgrade is quoting, in a codec shared with `sheet
paste`) · rich clipboard flavours, so a copy carries values and formulas as text and
nothing else · window-state persistence (needs a GSettings schema —
post-packaging) · autosave (the Mac's alone, by platform convention) · a manage-names dialog (the capability exists; `sheet name`
reaches it) · typing during a background recalc · locale argument
separators · **moving over a filtered-out or manually hidden row**: the arrow keys still
step onto a row that has no height, so the selection appears to stick until it passes the
run (`keymap.rs` is pure and knows nothing about the document, so skipping them means
handing it the hidden set — worth doing the first time it annoys somebody, not before).
**Print** (`doc/pdf-export.md` §9) and **sort** left that list (`doc/sort.md`), and so did
**find/replace** (above); **CSV left that
list** and has its own section below. The chart's
own gaps moved again: creating one from the GUI — now from a dialog built around a live
preview, which reads the table the way `chart-add --from` does and puts the chart beside it —
*editing* one (double-click, right-click → Edit Chart…, or *Edit a Chart…* from the palette,
which is the keyboard's way in), deleting one from that same menu, assigning a colour by hand,
a title, a legend, and every part of an axis are now built (`doc/chart-format.md`). What remains
of that row is keyboard-driven repositioning, which `chart-reshape` covers for a script.

**Filtering is built** (§9.4): the dropdown button in each heading cell of the range, a
value list behind it (`filter_ui.rs`, drawing `grind_sheet::filter::Picker`), and `win.filter` / Ctrl+Shift+L — reached from the cell
menu, since a filter is about a selection — to put a filter over the selection or clear it. Which rows that hides comes from the core and
is never stored (`sheet/src/filter.rs`), so the grid asks `App::hidden_rows` per paint and
draws those rows at zero height.

**The filter's list** is one `grind_sheet::filter::Picker` in every window. Typing ticks the values that
hold every word typed; values that only hold its letters in order follow unticked, since finding by a
guess is useful and choosing by one is not. Apply after a search keeps what was found and ticked alone,
unless *Add to what is shown* is. A window draws 500 rows and says how many more there are; the ones not
drawn keep their state. A column of 50,000 different values opens in 0.15 s
and narrows in under 0.1 s (`MEASURED` 2026-12-27, release build).

**A selection in a filtered table** is the rows that show. Copy, Cut, Delete, the fills, the fill
handle, every format and Formula to Value leave out what the filter hides, in every window and the
terminal: `sheet/src/app/shown.rs`, one `…_shown` beside each edit that names its cells. The command
line names them, and gets all of them. The status bar adds up the same rows, and its menu writes a
`SUBTOTAL` where rows are hidden. `MEASURED` (2026-12-27, LibreOffice 26.8.4.1, a list of five rows
under a heading, the middle two hidden, all but the last selected):

| Action | Rows a filter hides | Rows hidden by hand |
|---|---|---|
| copy, paste elsewhere | left out | copied |
| cut | the source is not emptied at all | copied and emptied |
| delete contents, bold | left as they are | done to them as well |
| fill down, drag the fill handle | passed over; a series counts what shows | passed over |
| paste one cell over the selection | passed over | overwritten |
| paste several rows over it | refused, nothing changes | overwritten |

Two answers differ here. Cut empties the rows it copied, since a cut that empties nothing is a copy;
and a row hidden by hand is filled like any other, so that there is one rule and not two. Several rows
pasted go one after the other into the rows that show, and past the table's end into the rows below it, so
that a copy pasted back over itself changes nothing; Paste Special and pasted formatting do the same.
Refusing, as LibreOffice does, would leave no way to do that.

**The document's own locale is a setting of the document, not of a cell** (`doc/ods-format.md`
§5.2). *Document Settings…* — the primary menu's document section, or the palette — is an
`adw::PreferencesDialog` with one searchable row, the locale, whose subtitle is what that locale
does to a number (`1.234.567,89 · 1234,5`, rendered by the core). It applies the moment it
changes, as one undo step, and the grid behind it follows at once: every number with no format,
and every format that names no locale of its own, is spelled the new way, and a number typed
afterwards is read that way too. A **new** document — *New*, or a window started with no file —
states the environment's locale (the setting `locale`, then `LC_ALL`/`LC_NUMERIC`/`LANG`), as
`grind sheet new` does; `none` in the setting pins no locale. The number popover's *Locale* is a dropdown now,
first row *Document — German (Germany)*, then every locale this build renders correctly by name
(`locale::KNOWN`); a format made in a document carries the locale explicitly, so LibreOffice
shows it the same on any machine. Above the popover's settings is a **live sample** — the active
cell as the settings would show it, `1.234,50 €`, from `App::shown_as` — and the strip's button
face says what the active cell is formatted as (`123`, `%`, `€`, `Date`, …). The row's search
matches by prefix, which is libadwaita 1.5's only mode: typing *Germ* finds German, *de-DE* does
not.

**CSV is built, both directions, and it is deliberately a picker and nothing else.** *Import
CSV…* and *Export CSV…* are two verbs in the primary menu's own section and two rows in the
palette (`Ui::import_csv` / `Ui::export_csv`) — the growth valve, not the format bar, since
neither reads or writes a property of the selection. An import lands at the **cursor**, in one
undo step, with the delimiter read out of the file's own content; an export writes the selection,
or everything the sheet uses when the selection is a single cell, and the **name** decides the
delimiter — `.tsv` writes tabs, which is what the save dialog's two filters are for. The
options a dialog would ask about (`--text`, `--formulas`, `--locale`, `--trim`, a delimiter the
sniffer got wrong) are `grind sheet import-csv`'s and are **a named gap here**: this is the
zero-prompt shape *Filter Rows* and *Format as Table* already have, and what a window settles
without asking is `csv::Import::sniffed` in the core, so no shell can read one file its own way. `doc/not-doing.md`'s "a CSV column typed by
hand" row is unchanged and is where the per-column question still lives.

**Hiding rows and columns by hand is built** (§5.4, `table:visibility="collapse"`) — the
persisted twin of the filter above, and orthogonal to it: `Sheet::hidden_cols`/
`Sheet::row_manually_hidden` in the core, `App::set_col_hidden`/`set_row_hidden`/
`hidden_cols`/`manually_hidden_rows`, and `sheet hide`/`--unhide` on the CLI. Right-clicking
a column or row header (`header_menu_model`, `ui_sheet_gtk/src/grid.rs`) hides it, or the
whole run under a header selection. `Grid::col_sizes`/`geom` fold the hidden set into
`Sizes` the same zero-width-track trick the filter already used for rows, so a hidden
column or row draws nothing and displaces nothing. The one thing filtering did not need: a
hidden run collapses its two neighbours' headers together, so `geom::Hit` gained
`HiddenCols`/`HiddenRows` for the marker standing at that collapsed boundary
(`Sizes::hidden_run`, tested headless in `geom.rs` — no display needed to prove a click
there finds the right run from either side) — a thin accent bar, clickable to unhide the
whole run in one step.

**Inline name hints are built** (`doc/view-modes.md` §3.1–§3.2, normative there): View → *Show Where
Names Live*, or
Ctrl+Shift+N, draws each named expression inside the cell it is bound to, once per anchor, with a
range outlined; and the formula bar gains a third stack page reading a formula through its names
(§3.3). Both are *readings* — the file is byte-identical with the mode on, which is what lets
them sit on a toolbar with no confirmation, no dirty flag and no undo entry. The arithmetic is in
`geom.rs` (`hint_rect`, `GridGeom::hint_cell`) and tests with no display.

**Role mode is built too**: View → *Show What Each Cell Is*, or Ctrl+Shift+R, colours every
cell's text by what
it is and suppresses the document's own colours while it is on — §4.5's decision, with a hairline
under any cell whose styling is being hidden and a **Roles** button in the status bar, since the
mode has to say it is on somewhere always visible. Its accessibility floor shipped in the same
commit rather than after it (§4.6): one distinct glyph per role at each cell's leading edge, a
corner triangle for the roles that are also diagnostics, and `Accessible::announce` speaking the
role and the name on every selection move. `theme::role_color` takes the hues from
`style::PALETTE` and walks each towards the theme's foreground until it separates from the
theme's background, so the mode reads on a dark sheet without a second table of colours;
`--render-to --overlay names|roles|all` renders a frame with the modes on.

M7 added four of its own, each named where it lives — three of them closed by M10 above.
What is left: formatting a **whole column** formats its used part rather than putting a
default style on the column, which needs `table:default-cell-style-name` to become
something the model can write (`Grid::target`).

## Verification

1. `cargo test` — all suites, including the corpus display round-trip and the preview
   contract test; `cargo clippy --workspace --all-targets` clean; `reuse lint` clean.
2. Loop C green both directions, `widths` case included (needs `soffice`).
3. `SHEET=target/debug/sheet examples/sample-sheet.sh /tmp/demo` exercises every new CLI
   surface.
4. `cargo run -p grind-sheet-gtk -- <densest sample>.fods`: open, scroll, edit, format, resize,
   save; reopen the saved file in LibreOffice — identical display.
   `--render-to <png>` after it draws one frame and exits, which is how a custom-drawn
   widget gets an output a machine can keep — `editor` §5's rule that every boundary wants
   a program exercising it where the UI cannot go. Not a user feature and not in the menus.
5. M6's script by hand: `=SUM(` + drag + `)` + Enter; one Ctrl+Z reverts edit and ripple;
   the spoilage banner appears on a document using non-Small-Group functions and never
   otherwise.

## Risks, honestly

1. `gtk::Text` Pango-attribute rendering fidelity — day-one spike in M6; the fallback
   (formula bar only + grid outlines) is defined and loses little.
2. `StyleContext::lookup_color` is deprecated without a replacement; the adw accent API
   is ≥1.6 — the CSS-named-color fallback covers 1.5.
3. RwLock write starvation during a background recalc — the busy/cached-viewport policy
   is the mitigation, and its ceiling is named.
4. `glib::Properties` `override_interface` syntax churns between gtk4-rs versions — the
   manual `ParamSpecOverride` path is the safety net.
5. Whole-range extent iteration in the engine (aggregates, whole-column references) —
   the shell clamps to `used_extent`; sparse range iteration in the engine is the
   eventual core upgrade.
