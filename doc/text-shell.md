<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The word processor's windows — S9 and S10

What the GTK and browser shells for `grind text` do, what they deliberately do not, and what
building them proved about the layout decision. Normative for those two shells the way
`doc/sheet-shell.md` is for the spreadsheet's; `doc/suite.md` is normative for the suite around
them.

Both shells are **minimal on purpose**: not a shell mirroring the spreadsheet's feature by
feature, but the floor R10 asks for — *a document type that only has a window is a product decision nobody
made*, and so is one that has no window. What each shell does not do is listed below rather
than discovered, and every line of it is a thing the CLI can already do.

## What is built

| | `grind-text-gtk` (S9) | `grind-web`'s document pane (S10) |
|---|---|---|
| Open, save | `.odt` and `.fodt`, file dialog and recent files | bytes in through the File API, out as a download — no path anywhere (rule 5) |
| Draw | custom widget, `snapshot()`: the pages as they print, `grind_print`'s raster, with the caret and marks over it (`doc/page-model.md`) | the pages as they print too, a canvas each, once the print module has loaded (PM7); one `<div>` per **laid-out line** until then |
| Pages | **Page Setup…** in the main menu (`page_setup.rs`): A3–A6 or the page's own size, landscape, four margins, through `App::set_page`; Ctrl+Enter starts a page (`App::break_page`) | Ctrl+Enter starts a page; *Page setup…* in the palette takes the page in words |
| Caret motion | arrows, Home/End, Page, Ctrl+Home/End — all answered by the core | the same set |
| Editing | type, Enter, Backspace, Delete | the same four |
| Markdown as you type | `**bold**`, `*italic*`, `__underline__`, `~~struck~~`, `` `code` ``, `# `, ``` — `App::type_markdown` | the same, same call. The two backtick notations were reported broken in every shell and each shell turned out to have its own reason — a dropped dead key here, an undrawn family in the window, an optional SGR in the terminal. All three are addressed; what is still owed is somebody typing on the reporter's own keyboard (`TODO:` at the top of `text/src/markdown.rs`) |
| Undo/redo | `App::undo`, in the core | the same, on the shared toolbar |
| Structure | outline dialog, go-to-address popover, Ctrl+0…3 for the first three heading levels | the same three, all inside the Ctrl+K palette (`doc/web-shell.md`) |
| Selection | Shift+arrow, Shift+click, dragging the mouse; typing or Enter over one replaces it | the same |
| Formatting | a **bar** (`format.rs`): the four booleans, Monospace, a font and a size drop-down, two colour swatches and Clear Formatting, all over the selection through `App::char_style`/`set_char_style`. Every one of the eight `CharStyle` properties is drawn as well as measured, and `Title`/`Subtitle` paragraphs get their own face | the same toolbar, plus colour and highlight, and every one of those drawn: the four booleans as classes, the values the document chose as inline CSS |
| Links | **Insert Link…** (Ctrl+K, also on the page's right-click menu): a popover at the caret that links the selection, edits the whole link the caret is on, or with neither inserts the target as its own linked text, and removes one — every write `App::set_link`, read by `link`/`link_at`. `[label](target)` typed is read as a link (`App::type_markdown`). Drawn underlined in the accent unless the run has a colour of its own; the pointer's tooltip names the target; **Ctrl+click follows it** — a URL through `gtk::UriLauncher`, a `#bookmark` as a jump. Text typed at a link's edge is not part of it | `[label](target)` as typed, through the same call, and drawn as a link; no popover and no follow yet |
| Clipboard | Cut/Copy/Paste over `gdk::Clipboard`, plain text; a newline is a block boundary either way, and a paste is not read as markdown | the browser's own, the same two halves |
| Block structure | Paragraph, `Title`, `Subtitle`, Heading 1–6, a bulleted and a numbered list from the format bar's first control, which also shows what the caret is in; Tab and Shift+Tab nest and un-nest a list | the same set, in the Ctrl+K palette |
| Tables | **Insert Table…** (Ctrl+Shift+T) makes one, and a table read from a file is **drawn as a grid**: equal columns across the measure, each row as tall as its tallest cell, a rule round every cell, and a merged cell as wide as the columns it spans. Every other verb reaches inside a cell unchanged — a cell holds blocks, so typing, formatting, Tab and the caret all work there because they never knew about tables in the first place | drawn as a grid too, since the UX pass — a CSS grid with `ui_text_gtk`'s answers (equal shares, a merged cell across its span), and each cell's lines broken at the cell's own width by the same lookup a motion asks (`ui_web/src/text/table.rs`) |
| Images | **Insert Picture…** (Ctrl+Shift+I) puts one in a paragraph of its own, and `grind text image` inserts one anywhere (`App::insert_image`); a block that is a picture — with or without a caption read alongside it — is decoded and drawn fit-to-column, the caption wrapped underneath, both sized into the flow from the picture and the caption rather than a line of text; reads either the schema's `office:binary-data` or a package's own `xlink:href` part. **Alt text** (`ui_text_gtk/src/alt.rs`): an `adw::Dialog` over the picture beside the caret — the picture itself on a card, an entry row for what a screen reader says, `grind_text::picture::advice` and a count under it as it is typed, and an optional long description — from the page's right-click menu, Insert ▸ *Picture Alt Text…*, Ctrl+Alt+A, and the *Add Alt Text* button on the toast an insert raises | drawn, as a `data:` URL, with the picture's title as its `alt`; a chip over its corner asks for alt text until it has some, and opens a `<dialog>` for it (`doc/web-shell.md`) |
| Details | a **utility pane** (`utility.rs`, `doc/native-chrome.md` §4.3): `grind_text::inspect`'s subject, facts and emphases as boxed lists, read-only, in a trailing `AdwOverlaySplitView`; off at first, the header bar's toggle, the View menu's *Details* and Alt+Return open it. Below 640sp it and the outline overlay the page and the format bar moves to the bottom (`narrow_layout`) | — |
| Cross-app | a `.ods` opens a banner: *"This is a spreadsheet"* + **Open in Sheet** | one bundle, so the other pane simply opens |
| Assertable output | `--render-to <png>`, one frame then exit | `ui_web/smoke.js`, jsdom, no browser |
| Packaging | `.desktop`, AppStream metainfo and a scalable icon under `io.github.fwilhe2.Text` (`ui_text_gtk/data/`), and `.deb` + `.rpm` built by `artifacts.yml` from the two `[package.metadata.*]` blocks — the twin of the spreadsheet's, since S11's binary split is what makes them two entries and not one | nothing to install |

Both are renderers that own nothing: every paint reads `App::get_viewport` and
`App::layout_block` and throws the result away. Neither has a text buffer, and neither has a
history — `GtkTextView`/`contenteditable` were declined for exactly that reason, in the
module docs of `ui_text_gtk/src/view.rs` and `ui_web/src/text/mod.rs`.

## What building them proved, and what it cost

**Path C works, and the terminal was not a special case.** `doc/text-layout.md` chose to put
line breaking in `grind-core` behind a `Metrics` trait so that three shells could not
disagree about where Down-arrow goes. There are now three implementations of that trait —
character cells (`unicode-width`), Pango, and the browser's canvas — and none of them needed
a change to the engine. The GTK shell's is about forty lines, the browser's about thirty.

**A shell may choose the face, and that is what makes headings work.** `grind_text::lay_out`
measured every run with the *default* character style when these shells were written, because a
run carried a style *name* and nothing else (`doc/text-core.md`). A shell that drew a heading
larger than it measured it would put every caret in that heading in the wrong place. Neither
shell does: it knows the block's kind, so it hands the core a provider already set to *that
block's* font, and the core does arithmetic in whatever unit it is answered in. The heading
scale is the same six numbers in both (`HEADING_SCALE`), so a document has one shape in both
windows — and there is a test in `ui_web` that says so.

> Half of that has since been fixed in the core rather than in a shell: a run now carries direct
> formatting, so `lay_out` projects each run's `CharStyle` into the four metric properties and
> hands *those* to the provider, per fragment. A bold word is measured bold without a shell
> knowing. The block-level half is unchanged and still the shell's — a heading is a *paragraph*
> style, and the paragraph family is still gated.
>
> **Both shells now draw what the core measures, by two different routes.** (`grind-text-gtk`
> has since stopped drawing with Pango at all: it shows `grind_print`'s pages, `doc/page-model.md`
> PM5.) `grind-text-gtk` built a line's Pango attribute list from the block's own `RunView`s
> (`ui_text_gtk/src/metrics.rs`'s `run_attributes`, one `pango::AttrInt` per
> bold/italic/underline/strikethrough run, clipped to the line and converted from the model's
> character offsets to the byte offsets Pango attributes are measured against) rather than one
> plain string per line — so a bold word in a file that already laid out bold now paints bold,
> with no change to the arithmetic that placed it there. `ui_web` draws the printed pages
> and keeps a reader layer beside them, where `runs::cut` breaks each block at every boundary
> the formatting and the spelling and grammar marks introduce (`ui_web/src/text/runs.rs`).
>
> The two used to be **unequal**, and the difference was the GTK window's: `run_attributes`
> emitted the four booleans and the line was then painted in a single theme ink, so a run the
> document coloured drew in the theme's foreground there and in its own colour in the browser.
> That is closed — the window emits all eight properties now, and the size reaches
> `Metrics::line_height` with them, which is what made honouring it correct rather than merely
> visible.
>
> `Title` and `Subtitle` get the same treatment one level up, in both shells: `Faces::of` checks
> the block's named style before its kind, because both are `BlockKind::Paragraph` with nothing
> else to key a face off, and each is given its own (larger, and italic for `Subtitle`) face
> alongside the six heading ones.

**An empty paragraph was one unit tall.** `layout::wrap` takes a line's height from the
fragments it was given, and a block with no runs has none, so the height fell back to `1.0` —
a correct line in a terminal and a one-pixel gap on a screen. Found by the GTK shell, fixed in
`grind_text::lay_out` (it now hands the provider one empty fragment), and pinned by
`an_empty_block_is_still_one_line_of_the_metrics_own_height` in `text/tests/app.rs`. This is
the second shell paying for itself.

**`App::caret_line` took one width and one provider for a motion that may cross into a block
set in a different face**, so Down-arrow out of a heading measured the paragraph below it with
the heading's metrics: invisible mid-line, wrong by a few characters at the ends, and wrong in
the same way in both shells because both were asking the same question. Recorded here rather
than worked around in a shell, because working around it would have meant a shell doing its own
line arithmetic, which is the thing Path C exists to prevent — and **fixed since, in the core,
which is the reason for writing it down here.** The three caret operations take a
`grind_text::Faces` instead of a width and a provider: a lookup answering "which measure and
which metrics is *this* block set in", asked as the motion reaches each block rather than once
before it starts. `grind_text::Uniform` is the every-block-alike case, named rather than implied
so that a caller reaching for it is *saying* the document is set in one face — what the CLI
measures with at `--width`, and what a terminal wants, since it has one font at one size.

Two things about the shape, both of which were forced rather than chosen. The trait is
`grind-text`'s and not `grind_core::layout`'s beside `Metrics`, because a *block* is the word
processor's vocabulary and **R8** keeps that out of the core; the core's half of the seam is
unchanged and still asks only how wide a piece of text is. And a block is *described* to the
lookup — its kind and its named style — rather than handed over, because `App` holds its read
lock for the whole motion, so an implementation that called `get_viewport` to find out what it
was being asked about would re-enter a lock it is already inside. Kind and style name are what
every shell keys a face off anyway: `Title` and `Subtitle` are paragraphs whose only signal is
the name.

**A workbook given to the word processor's GTK window is a spreadsheet** (X6): it is offered to
`grind-sheet-gtk` with the same banner an `.ods` gets, and that window imports it. The only
Excel code in this binary is `grind_xlsx::sniff`, behind the `xlsx` feature.

**A Word document given to it is a text document** (`doc/docx-import.md`): Open, the
command line and a file manager's *Open With* import it through `grind_docx::open` as a new,
unsaved document under its ODF name, with the report's sentence as a toast — `open_path`,
through `grind-open`, as for Markdown. The open dialog has a *Word Document* filter and the
`.desktop` file offers the window for Word's two media types, never as their default. The
terminal does the same, and so does the browser page.

## The gaps, written down

Deferred by decision, not omission. Nothing here is reachable in one shell and missing from
the other unless it says so, and everything here is reachable from the CLI (R9).

**The code view is read-only** (`doc/dsl.md` §6). Ctrl+Shift+U puts the document's projection
on the other page of a `gtk::Stack`; moving the cursor in it puts the caret in the block that line
projects. A stack rather than a paned split, for `doc/web-shell.md`'s reason. `code.rs` is a copy
of `ui_sheet_gtk/src/code.rs` with a different address vocabulary — there is no crate a widget
both GTK shells could use, since `grind-core` may not hold GTK types and neither application crate
may depend on the other (R8); the `ponytail` in both files says what the upgrade is and what
triggers it. The widget half is tested once, in `view.rs`'s `the_widget` harness.

**Check Document** — `grind lint`'s findings, as a list (`doc/dsl.md` §4.3). F8, the same
key `grind-sheet-gtk` uses, or the menu. `ui_text_gtk/src/lint.rs` is `ui_sheet_gtk/src/lint.rs`
with `loc` where that one has `a1`, and the two are copies for `code.rs`'s reason — the
`ponytail` there covers both. Activating a row puts the caret where the finding is, through the
same `view::caret_of` the outline dialog and the go-to box already use.

**Both shells.** No replace UI (`grind text replace` exists); `grind-text-gtk` has a find bar
since the UX pass, and `grind-web`'s palette is its answer. No footnotes, because
the core has none — `text:page-number` and the other named fields (`text:date`, `text:title`,
`text:file-name`) are also out, both for the same reason `doc/text-core.md` gives. Tables were
in this sentence until the core grew them; `grind-text-gtk` draws and inserts one now and
`grind-web` draws one and cannot insert one, which is that shell's gap rather than a shared one. `grind-text-gtk` shows
the pages as they print and zooms them (`doc/page-model.md`); `grind-web` shows one column. No RTL — excluded by decision in `doc/text-layout.md`. Tab stops are measured per
run rather than per line, so a line with several tabs drifts from where a word processor would
put them. A named-style picker stays out: a run's *named* style (as opposed to its direct
formatting) is a name this build keeps and does not interpret, and turning `Emphasis` into a set
of checkboxes would throw that structure away to draw it (`doc/text-core.md`).

**Bookmarks are visible now** (`doc/view-modes.md` §3.6). A bookmark is the named-range
analogue and it contributes no characters, which made it the one part of a text document a reader
could not see at all — a zero-width `Run` with nothing on screen to say it was there.
`BlockView::marks` carries them, and every shell draws them: **Show Bookmarks** (Ctrl+Shift+N) in
`grind-text-gtk`, `:names` in `grind-tui`, Ctrl+K → *Show where bookmarks are* in the browser, and
`grind text view --names` down a pipe. Nothing is written by any of them, which is the whole
claim; `--render-to --overlay names` draws a frame with the mode on. This window is the only one
that can say *exactly* where an anchor is — it already has `x_at` for the caret, so the mark gets
a tick at its own offset and its name at the end of the line it falls on. The terminal and the
browser put the name at the end of the line and nothing at the offset, which their own gap lists
say. **Not** a gap either shell closes: nothing here *creates* a bookmark — `grind text name` does
— and there is no list of them to jump between, since the go-to field already takes `#intro`.

**Images.** Both shells decode and draw one now — the CLI's own `--render-to` proof is
`Earthrise.fodt` and `Earthrise.odt`, a real photograph and caption LibreOffice wrote in both
physical forms, opening with the picture and its caption both visible rather than either
dropped; the browser pane draws the same bytes as a `data:` URL. Two things are true in both:
an image sitting *mid-sentence* — the
`text:anchor-type="char"` case, as opposed to a paragraph that is only a picture (optionally
followed by its caption's text, which reads the same way) — still draws as the placeholder
character (`\u{fffc}`) rather than the picture, because nothing here lays inline content out
around one yet; and an image is fit to the column width on its own terms, ignoring the
document's own `svg:width`/`svg:height` (`RunView::image`'s `ImageView::width`/`height`), because
turning an ODF length into device pixels needs a resolution this shell does not otherwise track.
A package's picture referenced by `xlink:href` into `Pictures/` (as opposed to embedded
`office:binary-data`) now resolves at read time in every shell (`doc/odt-format.md`'s "The image
itself may be a reference rather than bytes"), so this is no longer a gap.

**Selection and formatting: both shells have them now.** This used to be a *both-shells* gap
blocked on the model carrying only a run's style name. That blocker is gone
(`App::set_char_style`/`char_style`, `doc/text-core.md`) and both shells closed it the same way:
an anchor alongside the caret (Shift+arrow, Shift+click and dragging all extend it; typing or
Enter over one erases it first, the way every other editor's Shift key does), a toolbar of
toggles that read the selection's common formatting and write through `set_char_style`, and
drawing each run as the document formatted it rather than as one plain string. `grind-text-gtk`
does it with a Pango attribute list per line (`run_attributes`); `grind-web` draws the printed pages,
as every graphical shell does. Both give `Title` and `Subtitle` their own faces, so a document has
one shape in both windows. What the two do *not* agree on is how much of a `CharStyle` reaches
the screen, and that is the next paragraph's first line.

**`grind-text-gtk` only.** Four of the five things this section used to list are **closed**, and
they were closed here first because this is the shell the suite showcases:

* **A run's colour, highlight and size are drawn now.** `run_attributes` emits all eight
  properties of a `CharStyle` rather than five, so a document that coloured a word draws it in
  that colour. The size was the one of the three with a *reason* rather than an omission — a
  line's height is one `line_height` per fragment and `layout::wrap` takes the tallest, so
  honouring a size in the width and not in the height would measure a big word wide on a line too
  short to hold it — and the answer turned out to be to move all three halves at once:
  `metrics::size_units` is one parse feeding the attribute a fragment is *measured* with, the
  height it reports, and the attribute it is *drawn* with. A size in a unit this shell has no
  resolution for (`5cm`) is still left alone rather than guessed at.
* **The formatting bar is `format.rs` now**, and its admission test is `doc/sheet-shell.md`'s:
  a control belongs there when it reads and writes a property of the selection. That is the four
  booleans, a Monospace toggle (a *family*, which is what `` `code` `` stores), a font drop-down
  built from what Pango can actually resolve, a size drop-down, two colour swatches over
  `grind_core::style::PALETTE`, and one-shot Clear Formatting. The vocabulary is `format::Change`
  — a pure enum over `CharStyle`, so what a button does is answerable with no display.
* **The clipboard.** Cut, Copy and Paste over `gdk::Clipboard`, plain text both ways, which is
  what `grind-web` already did and what the matrix ranked third among the suite's divergences.
  A selection's blocks join with a newline going out and split into blocks coming back, and
  pasted text is deliberately **not** read as markdown: text from a clipboard is text.
* **Lists, `Title` and `Subtitle` are authorable.** Tab at the front of a block starts a list and
  nests one already in it, Shift+Tab un-nests and ends it, and the format bar's first control
  carries Paragraph, Title, Subtitle, Heading 1–6, Bulleted List and Numbered List (it was a submenu of the primary
  menu until the UX pass below). The
  named style is only ever *removed* when this window put it on: `Title` and `Subtitle` are the
  two names it can apply and draw, and a document's own `Quotations` is a name this build keeps
  and does not interpret (`doc/text-core.md`), so Paragraph leaves it alone.
* **Insert Picture** (Ctrl+Shift+I) reaches `App::insert_image` from a file dialog. The picture
  goes in a **paragraph of its own** below the caret's block rather than at the caret, and that
  is the decision that makes it visible: an image mid-sentence still draws as the placeholder
  character everywhere in this suite, so a menu item whose result was `\u{fffc}` would be a bug
  report. The MIME type comes from GIO's own content-type guess over the name *and* the bytes.

**Tables are drawn, and what that cost is worth writing down.** The grid was `geom.rs`'s and
`view.rs`'s, and is `grind_text::flow`'s since it was hoisted for the Mac, shared with
`ui_win32` — which is also when this window stopped leaving two gaps above a table and one below
it, and started indenting a list item inside its cell. A
`Slot` now carries the box a block was laid out in rather than only its height, because a block
in a cell is measured at the *cell's* width and nothing about the block itself says so — and
`view.rs`'s `Column` reads that same width back (`grind_text::flow::across`, which the flow is
built through as well), which is what makes Down-arrow inside a cell land where the ink is. **The columns are equal shares of the measure**, because the model
carries no column widths (`doc/text-core.md`: a table's own style is not read), so there is
nothing to honour and equal shares is the answer that never overflows. A click is answered by
`Flow::at`, which takes both coordinates now: the cells of one row share a band of the page, so
"which block" became a horizontal question as well as a vertical one, with vertical distance
dominating and horizontal only settling a tie.

What is still owed here: no shell in the suite can *merge* cells, add a row to an existing table
or set a column width — the model carries a span and draws one, and only a file can produce one;
the size ladder and the family list are a shell's, so a document that
sets `fo:font-size` in `cm` shows *Default* in the drop-down while keeping its own value in the
file; and Cut/Copy/Paste are plain text, so formatting does not survive a round trip through the
clipboard even within this window. Then the plumbing: no `grind-ui` crate — `doc/suite.md` extracts a
seam when a second caller pulls on it, and one *minimal* shell is not that evidence; this one copied the observer bridge, the `--render-to`
harness and the window-close latch, which is three data points and the right time to look again
is when either shell grows. No a11y beyond the floor
(`Accessible::announce` on every caret move, as M9 requires). The document is re-laid-out in
full whenever it or the width changes, so a very long document costs a pass per resize
(`ponytail` in `view.rs`).

**`grind-web` only.** Its own gap list has moved to **`doc/web-shell.md`**, which is where that
shell's answers live now — it grew a command palette, formatting, a clipboard and charts, and
"the same list, minimally" stopped being true. In short: no input method, the whole document is
in the DOM rather than windowed, and character advances are cached per character so kerning
between two of them is lost. The outline dialog and the go-to-address field are no longer gaps
— both are in the palette Ctrl+K opens, which is that shell's answer to a dialog.

## The UX pass — clearer at rest, and nothing that fails silently

A review of this window from screenshots, light and dark, rather than from its code. Nothing in
it is a new capability of the document; every item is the window saying what it can already do,
or stopping it doing the wrong thing quietly.

* **Click, then type, lost the first character** — and had since selection was built. A click
  plants the anchor *at* the caret so a drag has somewhere to grow from, typing left it there,
  and the character just typed became a selection the next keystroke replaced; two Backspaces
  after a click erased one character each side of it. The window's caret is
  `grind_text::caret::Editor`'s now, whose every edit leaves the anchor at the caret, and
  `a_click_then_two_keystrokes_types_both` pins it. No test had ever clicked and then typed twice.
* **The format bar works with nothing selected.** It used to go insensitive at a bare caret —
  so the bar looked broken at rest, and Bold-then-type, the most common way of asking for bold,
  did nothing. A control pressed there now sets the style the next character typed carries
  (`Doc::set_pending`, over the `resume` that `App::type_markdown` already took), and moving the
  caret first forgets it. **Ctrl+B, Ctrl+I and Ctrl+U** exist, over the same call; the window had
  none of the three.
* **The paragraph style is the bar's first control**, since *make this a heading* is what a
  writer reaches for most and the document's outline and its `§2.1` addresses are built from it.
  It passes the bar's admission test — it reads and writes a property of the selection — which a
  submenu three clicks into the primary menu never showed.
* **Double-click selects a word, triple-click the paragraph, Ctrl+A everything.** The word is
  `grind_text::word::around`'s, in the core so the next shell to want one agrees with this one.
* **A right-click menu on the page** (Cut, Copy, Paste, Select All), and the clipboard left the
  primary menu, which now holds the document and the window and nothing about the selection —
  the rule the spreadsheet's already kept.
* **The status bar is in words**: *Paragraph — Text body · 90 words* rather than
  `p14+11   paragraph (Text_20_body)   90 words, 22 blocks`. ODF's `_20_` escaping is undone
  for display. The address moved to where addresses are typed: the go-to box opens holding the
  caret's own (`p14+11`, selected), which teaches the notation at the one place it is used, and
  says what is wrong with an address inside the box rather than in a toast behind it.
* **Dark mode could not read a document's own colours** — a navy word vanished on the dark page.
  `metrics::Paper::ink` is `ui_sheet_gtk`'s `theme::ink` rule over the same `grind_core::color`
  arithmetic: lifted along its hue on the dark page, automatic ink on a highlight.
* **`GTK_A11Y=none` aborted the window on its first click**, in both GTK shells: the binding
  asserts `at_context()` is non-null and with accessibility off it is null. `theme::heard` asks
  the raw call, which can say "none".

The three it left owed are built too:

* **A find bar** (Ctrl+F, `find.rs`): a `gtk::SearchBar` under the format bar that searches as
  it is typed, **ignoring case** — `App::find_ignoring_case`, reached from the CLI as
  `grind text find -i` — with *2 of 7* beside it, Enter / Shift+Enter (and the entry's own
  Ctrl+G) to walk the hits, wrapping at either end, and Escape back to the page with the hit
  still selected, so typing replaces it. Seeded from a short selection. Which hit is next is
  `find::step`, pure and tested; the hits are asked for again at every step, since an edit
  between two presses of Enter makes a kept list wrong. Replace stays the CLI's.
* **Ctrl+Left/Right move by word** and **Ctrl+Backspace/Delete erase one**, over
  `grind_text::word::next_end`/`previous_start` — the end of a word going forward and its start
  going back, crossing into the next block the way a character motion does.
* **A keyboard shortcuts window** (Ctrl+?, and the primary menu), from `shortcut_rows` — written
  out because Ctrl+Left, Tab and the formatting keys are not all actions, and held to the action
  table by `every_declared_accelerator_is_in_the_shortcuts_window`.

## Four surfaces

The main menu had become the place every verb went: about forty entries in eight sections, verbs
at the caret among them, which broke the rule it was written under. The window now has the
spreadsheet's four surfaces (`doc/sheet-shell.md`, "The rule"), each with a test for what goes in
it, and one difference.

| Surface | Holds | Grows? |
|---|---|---|
| **Header bar** | Outline · Open · Save · Undo/Redo · Go to · **Insert** · … · Find a Command · **View** · Details · ☰ | No |
| **Format bar** (`format.rs`) | what reads and writes a property of the selection | No |
| **Right-click menu** (`view::context_menu_model`) | what acts on the thing at the caret: the clipboard, Link…, Edit Note… on a note's citation, Alt Text… and Replace Picture… on a picture, an Insert submenu, the paragraph's moves | Slowly |
| **Command palette** (`palette.rs`) + the menus | everything else | **Yes** |

- **The difference: Insert has a button.** Putting something in at the caret is what a writer
  does most after typing, and a right-click alone hides it, so Picture…, Table…, Link…,
  Footnote… and Endnote… are on a header-bar menu (`menus::insert_menu`) as well as in the
  right-click menu's Insert submenu and the palette. It is the one exception to "a verb lives in
  one menu", listed by name in `a_verb_lives_in_one_menu`, and **not a precedent**: the next verb
  about the caret goes in the right-click menu and the palette.
- **View** (`menus::view_menu`): the zoom row, Fit Width and Fit Page; the Outline, Details and
  Focus Mode as check items over stateful actions whose state follows the panes, however they
  were opened; Show Bookmarks and Show Source. The status bar keeps its zoom button.
- **The main menu** holds the document and the window, nothing about the selection, which
  `the_main_menu_holds_nothing_about_the_selection` checks against each verb's group: the five file
  verbs; Import and Export ▸, Print…, Page Setup…, Document Properties…; Find a Command…, Check
  Document, Spelling ▸, Grammar ▸, Word Count; Preferences, Keyboard Shortcuts, User Guide,
  About. Print Preview, Find and Go to are on their keys and in the palette; Import Report on its
  toast and in the palette.
- **The palette** is the spreadsheet's file, compiled into this crate with `#[path]` rather than
  copied (`doc/suite.md` has no shared GTK crate), over this window's own table of verbs
  (`actions`, `READINGS`): a verb in the table is in the palette, which
  `every_verb_is_in_the_palette_or_is_the_palette` holds. **Ctrl+Shift+P** opens it, since Ctrl+K
  is Insert Link here as in every word processor; the spreadsheet answers Ctrl+Shift+P too.
- **Keys moved.** Print Preview is **Ctrl+Shift+O**, LibreOffice Writer's (its global
  accelerator `O_SHIFT_MOD1` is `.uno:PrintPreview`, not rebound by Writer's module, 26.8.3.1,
  `share/registry/main.xcd`); the Outline keeps F9. The Windows window keeps Ctrl+Shift+P for
  Print Preview and Ctrl+Shift+O for its Outline.
- **Narrow** (below 640sp): the header keeps Outline, Undo/Redo, Go to, Insert and ☰; Open, Save,
  Find a Command, View and Details hide, and the main menu takes View in as a submenu
  (`menus::primary_menu_folding_view`), the zoom row as items. Everything hidden is in the main
  menu. The find bar no longer has a fixed width, which had been the narrowest the window could
  be.

## How to see them

```sh
scripts/run.sh text-gtk                     # the sample text document, in a window
cargo run -p grind-text-gtk -- report.fodt
cargo run -p grind-text-gtk -- report.fodt --render-to /tmp/page.png   # one frame, then exit
cargo run -p grind-text-gtk -- report.fodt --preview --render-to /tmp/preview.png  # Print Preview
cargo test -p grind-text-gtk                # geom, keys, and — where there is a display — the widget

# No X server and no Xvfb? Broadway is a display, and a headless browser is its compositor: with
# no client attached the windows are never mapped and nothing is drawn.
gtk4-broadwayd :7 & firefox --headless --no-remote --profile /tmp/ff http://127.0.0.1:8087/ &
GDK_BACKEND=broadway BROADWAY_DISPLAY=:7 cargo run -p grind-text-gtk -- report.fodt --preview --render-to /tmp/preview.png

ui_web/build.sh release && ui_web/smoke.sh release   # the browser boundary, in jsdom
scripts/run.sh web /tmp/grind-demo/sample.fodt       # served next to the page, opened with ?doc=
```

`cargo test -p grind-text-gtk` runs two kinds of test. What a key does, where a motion lands
and what an edit does to the selection are `grind_text::caret`'s (`intent_for`, `Editor`), and
tested there; the pages are `grind_print`'s. The widget tests in `view.rs` need a display and
**skip with a notice** where there is none, which is where CI runs: `.github/workflows/gtk.yml` installs the
GTK development packages and no compositor, on purpose.
