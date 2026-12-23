# Release notes

<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
SPDX-License-Identifier: CC-BY-4.0
-->

What changed for the people who use grind, release by release. `## Unreleased` is the draft of
the next release's notes: every change someone using grind would notice adds a line there as it
lands, and the release workflow publishes the section as it stands.

## Unreleased

### Breaking changes

### Changes

- The word processor on Linux has an Insert button (+) for a picture, a table, a link or a note, a
  View menu for the zoom, the outline, the Details pane, Focus Mode, bookmarks and the source, and
  Find a Command, which searches every command and lists the ones you ran last first. The main
  menu keeps the document and the window. Right-click a picture for its alt text, or a note's mark
  to edit the note.
- In the word processor on Linux, Print Preview moved to Ctrl+Shift+O, as in LibreOffice Writer,
  and F9 alone shows and hides the outline. Ctrl+Shift+P opens Find a Command, in the spreadsheet
  too.

- A chart's value axis can start and end where you say, and can be logarithmic: in the chart dialog
  on Linux, in words elsewhere (`y-min=90 y-max=auto y-log`), with `--y-min`, `--y-max` and
  `--y-log` on the command line, and `.y_min(90)` in a script. Charts in OpenDocument and Excel files
  that say so are drawn that way.
- Checking a text document can point out formatting done by hand: a bold or large line that looks
  like a heading and is not one, so the outline and the table of contents leave it out, and whole
  paragraphs a style should format. Both are hints: *Hints* in the GNOME window's Check Document,
  `:lint hints` in the terminal, `--hints` on the command line.
- A chart can be saved as a picture, SVG or PNG: *Export Chart…* on a chart's right-click menu,
  *Save the chart as…* in the browser, `:chart export` in the terminal and `grind sheet
  chart-export` on the command line.
- Two number formats are new in every program. *Duration* counts past a day (`37:30:00`, where a
  time shows `13:30:00`), and *Fraction* shows `3 1/2`, which you can then type as well. Excel's
  `[h]:mm` and `# ?/?` arrive with the formatting they had, instead of as `1.5625`, and `TEXT`
  understands both.
- *Repeat Header Row* puts a table's first row at the top of every page the table goes on over: on
  the menu of a right click in the table, `:header-row` in the terminal, and `grind text
  table-header` for more rows than one. `grind text table --show` says how many there are.

- A table's columns can be made wider or narrower: drag the edge between two of them, and the table
  keeps its width. *Equal Column Widths* on the menu of a right click makes them alike,
  `:column-width` and `:equal-columns` do it in the terminal, and `grind text table-width` on the
  command line.
- Cells of a table in a text document can be merged: select them and choose *Merge Cells* on the
  menu of a right click, and *Unmerge Cells* to have them back. The terminal says `:merge` and
  `:unmerge`, and the command line `grind text table-merge`.
- A table in a text document can be given rows and columns, and lose them, with the spreadsheet's
  commands: *Insert Rows Above*, *Insert Columns Right*, *Delete Rows* and the rest are on the menu of
  a right click in it. New ones look like their neighbours, and the table keeps its width. The
  terminal says `:insert-rows` and `:delete-cols`, and the command line `grind text table-insert` and
  `table-delete`.
- On Windows, *Delete Rows* and *Delete Columns* moved from the Sheet menu to
  Format ▸ Rows and Columns.
- Saving a large spreadsheet after changing how a cell looks takes about half the time, and opening
  one takes less time and memory.

### Fixes

- A chart in a file from LibreOffice can be moved, changed or deleted, and one added beside it: saving
  such a file was refused. Moving or resizing a chart keeps everything else about it, and the other
  charts of the sheet stay as they were.
- A table brought in as Markdown after another table was deleted no longer takes over the deleted
  table's look.
- A document could not be saved after typing in a table whose file states several equal rows or cells
  only once.
- In the scratch calculator, two numbers with only a currency sign between them, such as `3$5`,
  were read as one (35 dollars). They are refused now.
- A chart shows values below zero: bars hang from the zero line and areas and lines go under it. They
  were left out.
- Text beside a table cell that goes over several rows is no longer printed off the page when that
  cell is longer than the page: the cell goes on over the page break beside its other rows.
- Two table cells that disagree about the border between them show one border, as Writer draws it,
  and the text of a row's cells starts level under borders of different widths.
- A bordered paragraph in a table cell keeps its border clear of the text at a page break.
- A click in the empty part of a table cell puts the cursor in that cell. It went to the next cell
  when that one's text was nearer.
- A text document can be saved after a whole table is deleted from it. Saving was refused when the
  table came from LibreOffice, or had column widths.
- Backspace at the front of a table cell does nothing, and deleting a selection that reaches over
  cells empties them and keeps the table. Both joined the cells, and the document could then not be
  saved. A selection holding a whole table still deletes it, and a paragraph inserted, pasted or
  moved into a table lands in a cell.
- A numbered item moved out of a list nested in bullets stays numbered. That save was refused.
- An item with no text of its own in a Markdown file (`-` alone, or holding only a nested list) is
  an empty item. It was shown as its source, and the paragraph after it could become the item.
- Markdown export writes text that looks like markup as text inside a list too (`1. not a list`),
  leaves `-5` and `--option` at the start of a paragraph alone, and drops the spaces a paragraph
  starts with, which could move it into the list above or turn it into code.
- An outline address `grind text outline` prints for a heading below a skipped level (`§1.0.1`) is
  accepted by the other commands.
- Inserting or deleting rows or columns keeps what every other cell holds: a link and part-bold text
  in a cell further down were flattened to plain text on the next save, and a cell's validation and
  its column's default look stayed behind where the cell had been. A sheet with comments can now
  be saved after inserting a row above them, which was refused, and a picture in a cell moves
  along. A large sheet saves in seconds afterwards rather than minutes.
- Typing over a cell that has a comment, a picture or a button keeps them. That save was refused.
- Opening a time of more than a day for editing and pressing Enter keeps it. A cell holding 37:30
  offered `13:30:00`, and lost a day. A time below zero, `-1:30`, is read as one.
- A picture in a table in a page header or footer stands in its cell, not at the header's left edge.
- A table's columns are as wide as in LibreOffice Writer where the file gives their widths in
  proportion, or gives widths for only some of them.
- A table whose heading row is taller than a page, or nearly so, prints all its text. Rows went
  missing. A heading row is no longer left alone at the foot of a page either, and a row split over
  two pages fills the first to its last line.
- Hiding or showing a row keeps its page break and whatever else its style says.
- A number is rounded for display as it reads: 1.005 with two decimals shows 1.01, where it showed
  1.00, and a cell with sixteen decimals or more ends in zeros instead of stray digits.
- `INDEX` with one number counts along a single row, so `=INDEX(B1:M1;MATCH(...))` finds its cell. It
  answered `#REF!`.
- An argument left empty at the end is zero, as in LibreOffice and Excel: `=VLOOKUP(x;A1:B9;2;)` and
  `=MATCH(x;A1:A9;)` look for an exact match. They searched as if the list was sorted.
- On the tape, a span between two named lines reads those lines whatever they are called:
  `SUM(price:tax)` was refused as cells. The sum of no numbers is 0 there, not -0.
- Typing something that makes another cell an error, such as 0 into a divisor, recalculates the
  sheet and shows the error. Nothing was recalculated, and a banner blamed a missing function.
- Renaming a sheet of a saved spreadsheet keeps its filter, conditional formats, frozen rows and print
  ranges. They were lost on the next save, or the save was refused.
- A chart on a sheet with an apostrophe or a dot in its name follows the sheet when it is renamed
  and when rows are inserted, and other programs can read its ranges.
- Editing a cell in a row with merged cells keeps how the row's other cells look, and a checkbox under
  a merge is kept.
- Two merges of the same size side by side, made in a saved spreadsheet, are both saved. One was lost.
- Several saves that were refused, or never finished, go through: after freezing rows and letting
  them go, replacing a file's only sheet, taking a checkbox or its link away, clearing a filter
  under a new conditional format, and merging cells beside one.
- Inserting or deleting rows keeps the values of functions grind does not have. They became
  `#NAME?`.
- A filter that keeps no value is refused in every window: it hid every row, and a saved one came
  back as something else.
- The list of licences names what is in the program: some seventy libraries it never contained are gone.
- Undoing and redoing a change to a name keeps its capitals: `Rate` came back as `rate`.
- Deleting the only line of the tape that a span covers makes the span an error; it read two other
  lines instead. `SUM(#9)` on a tape of three lines is an error as `#9` is; it was 0.
- A chart made from a table with years across its top (`Region 2024 2025 2026`) takes them as names.
  They were drawn as values, two thousand high beside the figures.
- Fitting a column leaves room for the indent of its cells. An indented number was `###` after it.
- A name may look like a cell past the sheet's last column or row, as in Excel and LibreOffice:
  `RATE2026` was refused as a cell address, and a formula typed with it in a workbook that has the
  name read an empty cell and was 0.
- `=Sheet2!A1`, typed as in Excel, is answered with how to write it. It was taken as cells and came to
  an error; other sheet names were told already.
- Checking a saved spreadsheet reports a cell address without its brackets (`=S1+B7`) and Excel's
  names for sheets and functions. Only a formula being typed was told. A rate typed again as `-19%`
  is matched to the name that holds it.
- A cell formatted as a fraction shows its number. It was blank when the file was an `.ods`.
- A number format that asks for no digit before the point draws none, as in Excel and LibreOffice:
  `#,###` leaves a zero blank and `#.##` shows `.75`. Excel's `.00` shows 1234.5 as `1234.50`, where it
  showed `.1235`. A format that is words alone has no minus sign in front of them.
- A number format with a "not equal" condition (`[<>0]`) from LibreOffice keeps it. It was dropped, so
  every value was shown the way the exception is.
- The formula bar shows a range that ends in a function the way it was typed: `=A1:INDEX(B1:B9;3)`
  came back as `=[.A1]:INDEX([.B1:.B9];3.0)`.
- A spreadsheet whose names are each built from the next one used twice is checked and traced at
  once. `grind lint`, Trace and *Unused Cells* never finished on it, and a list of cells made that
  way (`~`) filled the memory; a list holds up to 1,024 references now.
- What a cell reads says that the answer is incomplete when a name it goes through is built with
  `OFFSET` or `INDIRECT`, as it does for a formula that calls them itself.
- While typing a formula, an arrow key inside a text such as `="yes;` no longer puts a cell address
  into the text.
- A `.grind` file whose null date is on no calendar, such as `1899-13-41`, is refused with its line.
  The day it rolls over to was taken.
- `LOG` with a base of zero, `FACT` of a number just below zero and `DB` for a year past the asset's
  life are errors, `DPRODUCT` of no records is 0, `TEXT` formats a number written as text, and
  `TEXTJOIN` takes a list of delimiters in braces.
- Editing a Markdown file whose last code block was never closed (no ``` at its end) keeps each line
  once. A last line of code that starts with a backtick was written twice.
- A negative number in a cell formatted as text (`@`) shows one minus sign, not two.
- The word processor window on Linux fits a phone-sized screen. The find bar kept it at least 470
  pixels wide even when hidden, and the header bar now keeps its main buttons and moves the View
  menu into the main menu.
- In a PDF, an accent the font places over a letter (x́) sits on the letter. It floated above it.
- A WebP picture shows on the pages on screen, as it did in the PDF.
- A paragraph's least line spacing ("at least" in Word) is kept. Its lines were set as close
  together as without it, so pages broke in other places than in LibreOffice.
- A bordered paragraph cut by a page break has its border closed on both pages and leaves room
  for it, and the background of joined paragraphs has no gap between them.
- A double border around a paragraph or a page is drawn with the widths the document states.
- The dots before a tab, as in a table of contents, fill the whole gap.
- A conditional-format rule keeps the range it was given: cells still blank below or beside the
  data, a whole column and an empty sheet are saved with their rules, and a rule from LibreOffice
  over blank cells is no longer cut short or lost.
- A picture used as a list's bullet stands where the document puts it, and a large one no longer
  pushes the text beside it down. A list item's second paragraph lines up with the first in
  documents from Word and older LibreOffice.
- The number of pages in a header or footer is written like the page number beside it: `iii of vi`,
  where it was `iii of 6`.
- Line breaks and repeated spaces between the words of a hand-written `.fodt` show as one space,
  as in LibreOffice, and the words under a reading aid (furigana) are shown.
- A picture shown at its own size is sharp on the pages on screen; it was slightly blurred. A PNG
  that cannot be read is a grey box there, as in the PDF.
- In a Windows picture (EMF or WMF), a line drawn after a curve starts where the line before the
  curve ended, as in LibreOffice, and a bitmap that states its colour masks in a longer header
  keeps its colours.
- A sum, average, count or other statistic over a long range such as `B2:B1048576` takes as long as
  the data it covers. Each one took about a second on an empty sheet, and a tape line naming a
  range past its last line, as `#2:#99999999`, was as slow.
- A date function given an argument past any calendar, such as `=EDATE(1;1E18)` or
  `=DATE(2000;1;9E18)`, answers `#NUM!`. It answered with a date that cannot exist, and a debug
  build stopped. Dates run to the year 32767, as in LibreOffice.
- A formula laid out over lines (`grind sheet eval --pretty`) takes as long as its length. A long
  chain of operators took time growing with the square of its length.
- A whole-column or whole-row reference such as `SUM(C:C)` counts every cell of an array formula in
  it. The cells it spills into below or beside its own were left out until the file was saved and
  opened again.
- The formula bar shows every formula in a form that enters back as the same formula. A sheet name
  that starts with a digit or holds punctuation is quoted (`'2024'.A1`), a name spelled `TRUE` or
  like a column stays a name, and a sign or a percentage beside a range keeps no brackets that were
  not in the formula.
- A number in a formula keeps every digit it was written with when the formula is saved or shown.
  It was rounded to fifteen significant digits: `=1234567890.1234567` saved as
  `=1234567890.12346`.
- A tape with a line whose currencies cancel out (`price * 9 usd`, `9% / 2 eur`) opens again after
  it is saved. It was refused as not a tape.
- A spreadsheet or text document with a control character or an unusual line separator (U+0085,
  U+2028) in its text, a formula, a name or a style saves as a `.grind` file that opens again. The
  character was written as it was, which the format forbids.

## 0.8.1 — 2026-12-19

### Changes

- A project `grind init` sets up recommends the KDL extension VSCodium can install as well as
  VS Code's, so a `.grind` is highlighted and checked in either editor.

### Fixes

- A fenced code block brought into an ODF document from Markdown is in a monospace font in
  LibreOffice too, and keeps its style, *Preformatted Text*, when LibreOffice saves it. It was set
  in the body's font and saved as an ordinary paragraph.
- The VS Code extension is built on a newer language client, which leaves behind three moderate
  advisories in the libraries it used (minimatch, semver).

## 0.8.0 — 2026-12-19

### Breaking changes

- Your settings are now in one text file, `~/.config/grind/settings.kdl`, and `grind settings` lists
  them, says where each value comes from and changes them. The old files are not read, so **choose
  your settings again: if you save anonymously, run `grind settings set identity.anonymous on`
  before you save anything else**. In the browser, choose the spelling language, the grammar
  settings and Fit on Open again too. Your personal dictionary is kept. The old commands are gone:
  - `grind locale de-DE` is `grind settings set locale de-DE`, and `--clear` is
    `grind settings unset locale`.
  - `grind identity --name "Ada Example"` is `grind settings set identity.name "Ada Example"`, and
    `anonymous` and `named` are `grind settings set identity.anonymous on` and `off`.
  - `grind text spelling de` is `grind settings set spelling.text de`, and `grind sheet spelling` is
    the setting `spelling.spreadsheet`.
  - `grind grammar builtin` and `off` are `grind settings set grammar.check on` and `off`, and
    `--style` is the setting `grammar.style`. `--ignore` and `--unignore` are
    `grind settings set grammar.ignore`, with every rule to ignore.
  - `grind sheet fit-on-open on` is `grind settings set view.fit-on-open on`.
- A setting that cannot be read, `GRIND_LOCALE` included, now ends a command with an error that
  names it. It was ignored before. A window says so and goes on without it, and until an unreadable
  anonymous setting is put right, documents are saved anonymously.

### Changes

- Footnotes and endnotes can be written and edited, in every window and on the command line:
  - Insert Footnote…, Insert Endnote… and Edit Note… ask for the note's text; in the terminal
    they are `:footnote`, `:endnote` and `:note`, and on the command line `grind text note`
    (`--endnote` for an endnote). A change keeps the formatting of the words it does not touch.
    Only the GNOME window edits a note of several paragraphs; the others ask for one line.
  - `grind text type`, `set`, `erase`, `split`, `format` and `get` take a place in a note: the
    place of its number, a slash and the place in the note (`p12+40/p1+3`).
  - Inserting, moving or deleting a note numbers the rest again, each kind on its own, as
    LibreOffice numbers them, and a cross-reference showing a note's number follows it. One undo
    puts the note and every number back.
  - Find, replace, spelling, grammar, `correct`, `lint` and the word count read the notes too; a
    finding in one is printed as `p12+40/p1+3`, and Go to and Problems take you to its number. A
    note holding a field or a picture is searched but left as it is by replace.
  - Converting to `.grind` keeps them, written `^[text]` where they are cited, and Markdown export
    cites each as `[^1]`, its text after the document's. It was a bare number.
- `grind sheet dependencies`, and `:dependencies` in the terminal, list what a cell reads and what
  reads it, as deep as asked. They name the conditional formats and charts that read it too, mark
  a cycle where it closes, name what refers to nothing, and say when OFFSET or INDIRECT may hide
  cells. The terminal marks them in the grid too, `<` what the cell reads and `>` what reads
  it, while you visit them. In the GNOME spreadsheet, *Trace Dependencies* (right-click, or the
  command palette) outlines what the cell reads with a solid line and what reads it with a dashed
  one, thicker one step away, and lists both beside the grid with what each cell shows; choose one
  to go there. In the browser, Ctrl+K ▸ *Trace dependencies* lists them in the side pane and
  marks them on the grid the same way. On Windows, Data ▸ *Trace Dependencies…* outlines them
  the same way and lists them; choose one to go there. On the Mac, View ▸ *Trace Dependencies*
  (or right-click) outlines them and lists them in the sidebar.
- The setting `document-form` (`GRIND_DOCUMENT_FORM`) set to `package` saves a new document whose
  name has no extension as `.ods` or `.odt`, the zip, instead of one XML file. A name with an
  extension, or a file already there, still decides. Save As in the GNOME windows and on Windows
  proposes that form for a new or imported document, and lists it first; on the Mac an untitled
  document saves with its extension, and in the browser it downloads under it.
- Every window shows your settings and changes them for every document: *Preferences* (Ctrl+,) in
  the GNOME windows' menu, *File ▸ Preferences…* on Windows, *Grind ▸ Settings…* (⌘,) on the Mac
  and *Preferences* in the browser's palette. In the terminal, `:set` lists them, `:set <key>`
  shows one and where it comes from, and `:set <key> <value>` changes it; Tab completes the key
  and the value. A setting a variable decides says so.
- Every setting has a variable that counts more than the file, such as `GRIND_SPELLING_TEXT=off`, so
  a script or a container needs no settings file.
- grind can run in a sandbox that sees only the folders you give it, for documents you do not
  trust: each release now has the `grind` command as a WebAssembly component,
  `grind-X.Y.Z-wasi.wasm`, for Wasmtime. `doc/wasi.md` has the commands.

### Fixes

- A message saying why an edit was refused, such as `p9 is past the end`, no longer begins with
  `xml:`, as if the file were broken.
- A paragraph holding a picture with a caption, as LibreOffice's Insert Caption makes one, can be
  saved after an edit. Saving refused it before.
- Footnotes and endnotes follow their marks while you edit. Typing before a mark, splitting its
  paragraph or erasing it moves or removes the note on the page at once, and gives its room back
  to the text; it waited until the document was opened again. Endnotes that follow the last line
  are no longer shown twice on that page.
- A footnote or endnote whose file gives its text no style is printed small and with a hanging
  indent, as LibreOffice prints it, rather than as body text.
- Typing in a paragraph LibreOffice saved with revision marks no longer pulls the words after a
  marked stretch into it when the document is saved.
- Headings numbered as items of a list keep their place and their numbers. Split in two with
  Enter, both halves stay in the list; saved after splitting or joining a paragraph, they keep
  their numbers; and a list item turned into a heading no longer makes the items after it count
  from 1 again once the document is saved and opened.
- A paragraph that names its style as LibreOffice shows the style's name, such as *Text body*, wears
  that style, as it does in LibreOffice.
- A paragraph given a page break keeps its spacing once the document is saved and opened again. The
  lines after the break moved up.
- A picture set among the words of a paragraph, as LibreOffice saves one by default, is drawn
  on the screen and in a PDF. It was a small box.
- A character none of grind's fonts has, such as Chinese, is a box on the screen, as it is in a
  PDF. It was blank, so a page of such text looked empty. In a PDF, the text after it keeps its
  colour; it turned black.
- A document in the packaged form (`.ods`, `.odt`) whose name has no extension, or an unusual one,
  stays packaged when you save it. It was turned into flat XML.
- A long column of formulas, each reading the one below it, no longer crashes grind when it is
  recalculated, and every cell gets its value. It crashed at about 4,000 cells.
- A cropped picture, or one centred on its line, keeps its look when you split or join the
  paragraph it is in. It lost it until the document was opened again.
- Saving a spreadsheet after a recalculation that changed a very long column is much faster.
- Uninstalling Grind on Windows no longer sometimes ends by asking for a restart.
- In a Word document, text after a tab no longer runs into the right margin: it wraps at the edge
  like the rest of the line.
- A document in a font you do not have, such as Corbel or Verdana, is set in a sans-serif
  substitute when the font is one, even if the document says otherwise.
- A page border is drawn round the page in ODF documents, and Word documents bring theirs along
  when they are imported.
- Items of a bulleted or numbered list in a Word document no longer stand apart with an empty
  line between them when the document leaves their spacing to Word.
- An empty table cell keeps its paragraph's style and its bookmarks when you edit the table.
  Saving dropped them, and with the style the row's height.
- A Word document with no settings of its own spaces its paragraphs as LibreOffice does.

## 0.7.0 — 2026-12-13

### Breaking changes

- The container image `grind-web` is replaced by two: `grind-web-static`, the page alone with
  documents staying on your device, and `grind-web-server`, which keeps them on the server.
  To keep the documents you have, move to `grind-web-server`; it now asks for a login.
  `deploy/README.md` has the steps, and the samples moved there from `ui_web/deploy`.
- The container image `ghcr.io/fwilhe2/grind` starts grind by itself: write
  `docker run … ghcr.io/fwilhe2/grind info book.ods`, without the `/grind` that had to come first.
  It works in `/work`, where a mounted folder goes.

### Changes

- Numbered lists in text documents: type `1. ` at the start of a paragraph, choose **Numbered
  List** where the headings are chosen, Ctrl+Shift+L on Linux or `:ol` in the terminal. **Bulleted
  List** and **Numbered List** switch the whole list the caret is in, and leave the lists nested in
  it alone. On the command line, `grind text list report.fodt p3:p7 --numbered`, and `--numbered`
  with `--list`; in a script, `numbered("text")`.
- Importing Markdown keeps numbered lists numbered, the number they start at included, and
  exporting writes them as numbers rather than bullets.
- A PDF tells a screen reader which lists are numbered.
- A container image for CI systems such as GitLab's, `ghcr.io/fwilhe2/grind:debian`: Debian with
  grind, git and jq, built again every week with Debian's security updates. The small image is
  smaller still, and grind copied out of it runs on every Linux distribution, Alpine included. The
  user guide has examples of both (9.6).
- In the browser, **Save** puts the document where it lives and **Download** hands you a copy, and
  the button says which it does. With `grind serve`, saving a new document asks for a name,
  suggesting its title, and keeps it on the server. Words beside the document's name say whether
  it is saved, a click on the name renames it, and a menu beside Save has *Save as…*, *Download a
  copy*, *Export PDF…* and *Earlier versions…*.
- In Chrome and Edge, the browser version saves to the file you opened, and asks where to put a new
  document. It asks first when another program changed the file meanwhile.
- In the browser, work you have not saved is kept in the browser as you go. If the tab closes or
  crashes, the start page offers it again under *Not saved*.
- In the browser, a right click opens a menu for what you clicked: cells, row and column headers, sheet
  tabs, charts, the sum in the status bar, and in a text document the paragraph, a link, a picture or
  a misspelt word with its corrections. Shift with the right click opens the browser's own menu.
- Inserting rows and columns has shortcuts: Alt+Shift with an arrow inserts on that side of the
  selection, Option+Cmd with an arrow on the Mac. Rows can now go below and columns to the right as
  well, and the new ones are selected.
- With the mouse, a small arrow on each row number and column letter, on Linux and in the browser,
  opens a menu to insert, delete and hide. The browser also has an **Insert** button, the Windows
  and Mac **Insert** menus start with rows and columns, and so does **Insert** in the Mac toolbar.
- Right-clicking a row number or column letter offers insert, delete, hide and size on Windows and
  the Mac too, and on Windows a right click outside the selection moves it to what was clicked.
- In the terminal, `o` and `O` insert a row below and above.
- In the browser, opening another document asks first when the one you have is not saved.
- In the browser, a × beside the document's name closes it, asking first when something is not
  saved. It replaces the palette's *Welcome screen*. After a save the page no longer warns about
  unsaved changes.
- `grind serve` works as installed from the Linux packages: they bring the browser page with them,
  which makes the command line's package about 20 MB instead of 11.
- With `grind serve`, a document's name can have folders in it: saving or renaming to `trip/packing`
  puts it in the folder `trip`, making it when needed, and the page lists documents by folder. For
  scripts: the name in a rename is now the whole path, so a name alone moves the document to the
  top.
- With `grind serve`, **Copy link** in the command palette copies an address that opens the
  document you have open, for anybody who can reach your server.
- With `grind serve`, **Open…** in the browser offers the server's documents as well as a file
  from this computer.
- `grind serve --history` keeps every save as a version, making the folder a git repository if it is
  not in one. A file another program changed is kept as it was before the first save over it. The
  `grind-web-server` image does this, so *Earlier versions…* works in a container too.
- The Docker Compose sample for `grind-web-server` has a login and, with a second file, HTTPS for
  your other devices.

### Fixes

- In the browser's spreadsheet, Enter and Tab move to the next cell when you are not typing in one,
  instead of opening it. Enter after a run of Tabs starts the next row in the column you began in.
- In the browser, clicking into the formula bar and typing adds to what the cell holds instead of
  replacing it, and an address typed in the name box replaces the old one. Going elsewhere, or
  pressing a button, while typing in a cell stores what you typed in the cell it belongs to.
- On Linux, Enter and Tab step over merged and hidden cells after an entry too.
- In the browser, the start page scrolls to its top in a window too short for it.
- Inserting or deleting rows or columns while typing in a cell stores what was typed first. A formula
  that is not finished stays open, and nothing moves under it.
- In the browser, dragging over cells no longer selects their text as well, every row number
  beside the selection is highlighted, clicking a column or row header no longer jumps to the far
  end of the sheet, and dragging along the headers selects several columns or rows.
- A numbered list nested in another counts from where LibreOffice counts it, and a level its style
  says nothing about shows a number rather than nothing.
- The numbers a list shows are the numbers its saved file shows, after items were added, moved or
  taken out too.
- A `.grind` text document keeps superscript, subscript, small capitals, letter spacing, kerning
  and a change of case, which it dropped. By hand: `m[2]{super=#true}`.
- Superscript text made bold, or no longer bold, stays superscript on the screen as it does in the
  saved file.
- A new bulleted list stands where it will stand when the file is opened again.
- Editing a list item that is indented further than its list, in a Markdown file, keeps its number.
- Saving a document as Markdown leaves out its generated table of contents, as the Markdown export
  does.

## 0.6.3 — 2026-12-12

### Changes

- A Markdown file opens as itself and Save writes it back as Markdown to the same file, changing
  only the lines of what you edited, in the file's own list markers, emphasis and line width.
  Raw HTML, front matter, footnotes and link definitions are kept as they were, shown as their
  text; formatting Markdown cannot say, such as underline or colour, is not offered.
- The command palette lists the commands you ran last first, and the terminal's command line
  brings them back with ↑ and ↓.
- The welcome screen offers documents to start from — a monthly budget, shared expenses that
  work out who owes whom, a letter and meeting notes — the Linux windows' menu has them under
  New from Starter, and `grind sheet new --from budget` or `grind text new --from letter`
  starts one on the command line.
- Tables travel between programs: a table copied from a web page, a word processor or another
  spreadsheet pastes as cells, cells pasted into a text document become a table, and cells
  copied from either carry a table that a word processor or a mail program pastes as one.
- A document dropped on a window opens, imported if it is a workbook, a Word document or a
  CSV, and a picture dropped on a text document goes in below the caret.
- Focus mode in the word processor hides everything but the page, fills the screen and keeps
  the line being typed in the middle: F11, or View ▸ Focus Mode, the palette or `:focus`.
- While text is selected, the word processor's status line says how many words the selection
  holds, beside the document's own count and reading time.
- A duration typed, pasted or imported from CSV (`2 days`, `90 min`, `1 week`, `2 days 4 hours`,
  `half day`) is a number of days and shows as `7 days`, so a column of them adds up.
- A picture in a text document can be taken hold of on the Linux word processor: a click
  selects it with handles, dragging it moves it to another place in the text and dragging a
  handle resizes it, a corner keeping its shape unless Shift is held. `grind text move-image`
  and `grind text resize-image` do the same on the command line.

### Fixes

- A large workbook opens without the window freezing when Fit on Open is on: fitting a sheet
  of thousands of rows took tens of seconds, spent checking the spelling of every cell it
  measured, and now takes about a second; scrolling such a sheet no longer checks the same
  words again at every step.
- Documents with many pictures scroll and zoom without stalling: pictures are drawn several
  times faster, and the Linux word processor stretches the pages while a zoom is under way and
  draws the pages beside the view before they are scrolled to.
- The Linux word processor asks before New, Open or a starter replaces unsaved changes, as the
  spreadsheet does, and both ask before a dropped document replaces them.
- A table of contents whose entries hang their numbers prints the dot leaders up to every page
  number, however short the entry's title.
- A link that names a character style stating no look of its own prints as plain text rather
  than in navy and underlined, as LibreOffice prints it.
- A Word list whose bullets are written in Wingdings or Symbol as ordinary letters shows its
  squares, arrows and ticks rather than a `§` or an `l`.
- A Word document's paragraphs keep Word's gap between them: the larger of one's space below and
  the next one's space above, not both added, so long documents no longer run pages over.
- Tab stops a Word paragraph inherits from its style stay where Word puts them, including stops
  a style clears and stops under an indented paragraph.
- A Word table styled with a header row, banded rows or a first column shows them: their
  shading, borders, bold text and alignment, in Word's order, as the table asks for them.
- Text in a Word table keeps its table style's font size and alignment where Word lets the
  table style decide.
- A Word table of contents shows its entries as plain text with dot leaders, not as blue
  underlined links.
- A list numbered `01, 02, 03` or `001, 002, 003` (up to five digits) shows its numbers padded
  with zeros.
- A Word list numbered `01, 02, 03` or `001, 002, 003` (Word's custom formats up to five digits)
  keeps its zeros when imported.
- Text whose font is a list of alternatives, as text pasted from a web page often is
  (`'Droid Sans Mono', monospace`), prints in the first of them there is, not in a serif face.
- Text after a tab whose stop lies past the right margin stays inside the margin, as
  LibreOffice prints it: right-aligned at the margin and wrapped, or on the next line, rather
  than running off the page.
- A Word document's tab stops past the right margin stay where Word puts them, in the margin.
- A running head showing the chapter shows its number too (`2.2 Processing Unit`) and, in a
  header, the chapter in force at the top of the page rather than the one the file last saved.
- A header or footer of a fixed height keeps that height, so the text below it starts where
  LibreOffice starts it.
- A heading number or list label prints in the character style its numbering names — a
  chapter number in large grey figures, say — and its line grows to fit it.
- A Word document's sections number their pages as Word does — Roman numerals in the front
  matter, say — rather than always in Arabic.
- An unnumbered heading in a Word document with numbered headings starts at the margin, not
  indented as far as the numbered ones.
- A Word paragraph with automatic spacing before or after (common in text pasted from the web)
  gets the space Word gives it, rather than the number stated beside it.
- A Word list or heading number keeps its own font, size and colour — a large grey chapter
  number, say — rather than taking the text's.

## 0.6.2 — 2026-12-11

### Changes

- Scroll past a row Grind recognizes as column headings and it offers to keep that row in view;
  accept once with *Freeze Row 1*. In the terminal, the status line offers `:freeze 1`.
- While typing at the end of a spreadsheet cell's text, Grind offers a matching entry already in
  that column; press Tab to complete it.
- In a dark theme, light cell fills are toned down on screen, while the saved colours stay as
  chosen.
- Select a cell showing an error and the status bar says which cell caused it, such as
  *B4 is text: "n/a"*; click it to go there. In the terminal, `:cause` goes there.
- Typing in a text document sets quotes in the paragraph's language (“…” in English, „…“ in
  German, «…» in French), turns `--` into an en dash and `...` into an ellipsis, and leaves code
  as typed. Ctrl+Z once gives back the characters as typed.
- Drag a heading in a text document's outline onto another to move its whole section there, in
  one undo step. On Windows, Move Up and Move Down in the Outline dialog; in the browser, Move
  section up and down in the command palette; in the terminal, J and K in `:outline`.
- Windows on Arm gets its own build of the Windows app, attached to each release as
  `grind-win32-…-aarch64.exe`, running natively instead of emulated.

### Fixes

- Pressing Enter on an empty list item in a text document now ends the list instead of adding
  another empty item; in a nested list it steps out one level.

## 0.6.1 — 2026-12-09

### Fixes

- On the Mac, zooming a spreadsheet now zooms the column letters and row numbers with the cells.

## 0.6.0 — 2026-12-08

### Changes

- Ctrl+A in a sheet first selects the block of filled cells around the cursor, ready to make a table or chart from; each further press takes in the nearest block, then all the data, then the whole sheet.
- Drag a sheet's tab onto another to move the sheet there, in one undo step; formulas keep
  naming the sheets they named. On the Mac, drag the sheet's row in the sidebar; in the terminal,
  `:sheet-move 1`; on the command line, `grind sheet move book.ods Data 1`.
- The browser, Windows and Mac windows have a fill handle: drag it to continue a series, or
  double-click it to fill down as far as the column beside it goes. The terminal does the same
  with `:extend` and `:extend B20`.
- Paste Special in every window: paste transposed, or adding, subtracting, multiplying or
  dividing into the cells under the selection — Edit ▸ Paste Special on Windows and the Mac,
  *Paste transposed*, *Paste multiplying*, … in the browser's palette, `:put-transposed`,
  `:put-add`, … in the terminal.
- A document opens at the size, zoom and Details pane its window last had, on Linux, Windows and
  macOS.
- The sum on the status bar is a button: click it to copy the number, or right-click it to put the
  sum, count or average of each selected column in the row underneath.
- Deleting rows or columns, sorting, fitting and Normalize Number Locale say what they did in a
  passing message with Undo; on Windows and in the terminal it names the key that takes it back.
- Undo and Redo say what they would do — *Undo Typing in B4*, *Redo Insert rows 4–6* — in every
  window's menu or tooltip and on the terminal's status line, and `grind info` shows it in a
  `--session`.
- After an undo or a redo, the cells or paragraphs it changed light up for a moment and fade, and
  a spreadsheet scrolls to them when they are out of sight; the terminal marks them until the
  next key.
- Every window shows a document's properties — its title, subject, keywords, author and dates —
  under Document Properties, and edits the title, subject, description, keywords and author
  there, as one undo step written by the next save (`:properties` and `:meta title …` in the
  terminal).
- Exporting a PDF asks what it should say about the document: every property, anonymous (no
  author, a fixed date), or none at all. `grind text export-pdf --without-properties` leaves them
  all out, and `:pdf --anonymous` and `:pdf --without-properties` do it in the terminal.
- A picture in a text document can be replaced from its right-click menu — Replace Picture…, or
  Replace Image… on the Mac. The new one keeps the old one's width and alt text and takes its own
  shape. `grind text image --replace` does it from the command line.
- `grind text inspect` says what a caret or a range is — its kind of block, its words and
  characters, its link, which emphases are on, off or mixed — and what can be done with it.
- The Linux spreadsheet window has a Details pane, opened from the header bar, that says what
  is selected — its size, sum and average, formulas and formatting, or a chart's kind. In a narrow
  window the pane lies over the cells and the format bar moves to the bottom.
- Mac windows have an inspector at the right, open at first: it says what is selected, with a
  range's size, sum and average, or a selection's words, characters, table cell and link, and holds
  the formatting, in Text, Number and Cell tabs for cells. View ▸ Show Inspector (⌥⌘I) and the
  toolbar's last button open and close it.
- The Mac toolbar has the sidebar button, Insert, Sort, Filter and Zoom, and the inspector's
  button; the formatting moved to the inspector, and View ▸ Customize Toolbar… puts any of it
  back.
- The Linux word processor has a Details pane too, from the header bar or the main menu, and
  in a narrow window the format bar moves to the bottom and the outline lies over the page.
- `grind text link` at a cursor position, such as `p3+5`, now changes the link there or puts the
  target in as its own linked text, where it used to refuse.
- The Linux windows open their Details pane with Alt+Enter, and their main menu with F10, as
  GNOME programs do.
- Windows open maximised, on Linux, Windows and the Mac.
- Linux header bars and the Windows command bar have a Save button.
- Bookmark Here… on Windows is Ctrl+Shift+F5, as in Word, where Ctrl+Shift+B is bold.
- The terminal links with `:link <address>` and unlinks with `:link!`, and the browser's palette
  has Link… and Remove the link.
- The Windows and Mac programs make links: Insert ▸ Link… (Ctrl+K, ⌘K on a Mac) links the
  selection or edits the link under the cursor, and Remove Link takes one away. The Windows
  command bar offers both.
- The Windows program's text documents have the command bar and the Details pane too: the bar
  offers a table, a picture or a bookmark at the insertion point, and the pane counts the words
  of the selection and says which emphases are on.
- The Windows program's spreadsheet has a Details pane, as File Explorer has: View ▸ Details
  Pane, Alt+Shift+P or the button at the end of the command bar shows what is selected — its size,
  sum and average, formulas, and which formatting is on — or a chart's kind.
- The Windows program's spreadsheet has a command bar in place of its format strip, as File
  Explorer has: undo, the clipboard, bold, italic, underline and the number format, then buttons
  for what is selected — sorting, filtering and a chart over a range, inserting, hiding and sizing
  over whole columns or rows, another kind or Edit and Delete over a chart. The rest of the
  formatting is behind … at its end.
- The Windows program's menus are grouped the way office programs usually group them: File, Edit,
  View, Insert, Format, Sheet, Data, Tools and Help. Inserting a chart, a function, a picture, a
  table or a bookmark is in Insert; Format has submenus for alignment, numbers, cells, rows and
  columns, charts and paragraph styles; spelling, grammar, Check Document and the scratch
  calculator are in Tools; names are under Sheet ▸ Names, and Freeze Rows and Columns is in View.
- `grind sheet inspect` says what a range, whole columns or rows, or a chart is: its size, what its numbers add up to, its formulas, which formatting is on, off or mixed, and what can be done with it.

### Fixes

- In the Linux spreadsheet window, typing goes on into the next cell after Enter or Tab: the
  keyboard was lost to the window while the edit's recalculation ran.
- Opening an Excel workbook or a Word document says nothing when everything came across. When
  something did not, a warning names it and stays until you close it, and Import Report — in
  the menu, the browser's palette, or `:report` in the terminal — lists everything the import
  carried and left behind, down to each cell whose formula was kept as its value.
- On Windows the yellow notice bar — after inserting a chart, say — has a close button, and Esc
  closes it too; it no longer stays up until the next edit.

## 0.5.1 — 2026-12-06

### Fixes

- A table of contents keeps its links' look — navy and underlined in a LibreOffice document — when its page numbers are brought up to date.
- Page numbers a page style or field writes in roman numerals or letters print so, in headers, footers and tables of contents.
- A Word list item whose own indent differs from its list's starts its text at its own indent,
  with its wrapped lines under it, as Word sets it.
- The GNOME window's formula bar no longer colours words in a text cell that happen to read like
  cell references (`RAS0403`, `[note 5]`); only a formula's references are coloured.
- A negative number that rounds to zero shows as `0`, not `-0`, as LibreOffice and Excel show it.
- Rows LibreOffice sized to fit their text are at least as tall as a row of grind's own, so a
  spreadsheet made there no longer shows its text crowded against the top of each cell.
- A header's or footer's table is drawn with its cell fills and borders, and its rows as tall as
  they are set, so a coloured header band with a white logo no longer prints white on white.
- A Word section that starts its page numbers again (from 0, say, for a cover) is numbered so.
- A Word document whose title page has no header or footer of its own no longer shows the
  running ones there.

## 0.5.0 — 2026-12-05

### Breaking changes

- The command line follows your locale as the windows do: a new spreadsheet, a new number format,
  a CSV import and `grind calc` spell numbers the way `GRIND_LOCALE`, `grind locale` or your
  system's `LANG` says, where they used to state none. A script that must write the same file on
  every machine sets `GRIND_LOCALE` first (`en-US`, `de-DE`, or `none`).

### Changes

- Array formulas calculate, in a LibreOffice document and in an Excel workbook, where import
  used to drop them and keep only their last results: each cell of one shows its part of the
  result, `{=SUM(A1:A4*B1:B4)}` is the sum of the products rather than one of them, and saving
  keeps them array formulas. Their cells change together; to change one, clear all of it.
  Recalculating such a document no longer turns their answers wrong.
- A formula can hold a list of constants in braces, `{1;2;3}` with `|` between rows, as
  LibreOffice writes it: `=SUM(COUNTIF(A1:A9;{"red";"blue"}))` counts both colours, and
  `=VLOOKUP(B1;{1;"low"|10;"high"};2)` looks a value up in a table written into the formula. An
  Excel workbook's `{1,2;3,4}` imports as one, where it used to lose its formula.
- Rows and columns can be inserted and deleted on a sheet with checkboxes, charts or array
  formulas, or one a checkbox or chart elsewhere reads: a checkbox and an array formula move
  with their cells, and a checkbox's link and a chart's ranges follow as a formula's references
  do. Only an edit through the middle of an array formula is refused. A chart made in
  LibreOffice keeps everything it had, its own axes and number formats included, when rows move
  under it or its sheet is renamed, where saving used to be refused.
- Excel's AGGREGATE calculates, in a workbook from Excel and in a LibreOffice document: a total,
  count, average, median, largest or percentile that leaves out hidden rows, errors or other
  subtotals, as its second argument says. Written `COM.MICROSOFT.AGGREGATE` in a formula, as
  LibreOffice writes it: `=COM.MICROSOFT.AGGREGATE(15;6;[.A1:.A9]/([.B1:.B9]="red");1)` is the
  smallest value on a red row, the others dividing by zero and skipped. A subtotal over cells
  that call AGGREGATE leaves them out, as it does other subtotals.
- MMULT, TRANSPOSE, MINVERSE, MDETERM, MUNIT and FREQUENCY calculate, as LibreOffice and Excel
  do: in an array formula each fills its cells, and inside another function it is the whole
  table — `=INDEX(FREQUENCY(B2:B30;{50;100});2)` counts the values above 50 and up to 100.
- A formula over the same cells on a run of sheets, such as `=SUM(Jan:Mar!B2)` from Excel or
  `=SUM([$Jan.B2:$Mar.B2])`, now calculates as LibreOffice does instead of showing #REF!: totals,
  counts, averages and the other aggregates read every sheet from the first to the last, while
  lookups and conditional sums over one say #VALUE!. Deleting the first or last of those sheets
  narrows the range to the sheets that are left, as LibreOffice does.
- A formula can join references with `~`, as LibreOffice writes `=SUM(A1:A3~C1:C3)`: totals,
  counts and COUNTIF read every part, AREAS says how many parts there are and INDEX picks one.
  Excel workbooks that write a union `(A1:A3,C1:C3)` or an intersection `A1:C3 B2:B4`, in a
  formula or in a name made of several blocks, now keep them instead of losing them.
- A filter's list of values puts text in the order a sort does, so `Äpfel` is listed with the
  other words starting with A rather than after Z.
- Sort Ascending and Sort Descending order the selected rows, or the table the cursor is in, by
  the cursor's column, keeping a heading row in place: in the cell menu and Find a Command in
  the GNOME window, the palette in the browser, Data ▸ Sort on Windows, Edit ▸ Sort on the Mac,
  and `:sort` and `:sort desc` in the terminal.
- `grind sheet sort book.ods A1:D20 C B:desc` sorts a range's rows by one or more of its columns,
  as LibreOffice does: numbers before text before errors, empty cells last, text in the order the
  document's language puts it (in Swedish, å, ä and ö after z), case ignored unless `--case`. A
  heading row is recognised and stays put (`--header`/`--no-header` to say so), and one cell sorts
  the table around it. Each row's formulas, formats and hiding move with it, and undo takes it
  back.
- Fit Content to Cells, Fit Column Width and `grind sheet fit` are gentler, in every window: a
  column makes room for its numbers and for the text the next cell would cut, but no longer for a
  title or note that can run on into empty cells, nor all of one far longer than the rest of its
  column. A title on a coloured band keeps the band under it, an empty column keeps its width,
  and a row keeps its height unless that cuts its wrapped text or leaves two lines spare.
- Scientific number formats show as they do in LibreOffice and Excel: `1.23E-05`, and `12.3E-6`
  for an exponent in steps of three. They are read from ODF files and Excel workbooks, where
  they used to show the plain number, and saved back.
- View ▸ Fit on Open (`grind sheet fit-on-open on`) opens every spreadsheet fitted, on screen
  only: the file keeps its own sizes and is not marked changed, Keep These Sizes writes them, and
  turning it off shows the file's own again. Off unless you turn it on.
- `grind locale de-DE` remembers the locale your new documents spell numbers in, `none` for no
  locale and `--clear` to follow the system again; with nothing given it says which locale is in
  force and where it comes from.
- `grind lint` finds numbers spelled two ways in one spreadsheet: a number format in another
  locale (`1.234,50` in a document that writes `1,234.5`), a number stored as text (`1,5` where
  decimals take a point), and text such as `1.234` that could be a thousand times more or less.
  `grind sheet normalize-locale` puts it right in one undo step: formats follow the document's
  locale (or the one `--to` gives it), numbers stored as text become numbers, and the
  ambiguous ones are listed for you to decide. Every window has it as *Normalize Number Locale*.
- Mark Cells with Findings (View menu, Shift+F8) puts a small triangle in the corner of every
  cell Check the Document finds something wrong with — orange for a warning, red for an error —
  so a column that mixes `1,5` and `2.25` shows each cell that needs fixing. Point at one, or
  move to it, to read what is wrong. `:findings` in the terminal, and
  `grind sheet view --findings` lists the same from the command line.
- `grind sheet clone-format book.ods A1:B1 A3:D20` copies a range's look — bold, colours,
  borders, alignment, number format — onto another, leaving the values alone. Every window has
  it as Copy Formatting and Paste Formatting (Copy Style and Paste Style on the Mac); in GNOME
  the brush at the start of the formatting bar does it in one stroke.
- On Windows and macOS a new spreadsheet starts in the locale of your Region settings, as it
  does on Linux, unless `grind locale` or `GRIND_LOCALE` says otherwise.
- A hidden sheet stays hidden: a spreadsheet opens on its first visible sheet, hidden sheets
  have no tab, and an Excel workbook's hidden sheets come in hidden rather than shown.
  `grind info` marks them `hidden`.
- Frozen rows and columns are kept: an Excel workbook's come in frozen, a document saved by grind
  keeps them for LibreOffice, and `grind info` says how many a sheet freezes. Every window keeps
  them in place while the rest of the sheet scrolls.
- Hide a sheet, and show a hidden one again, from any window — the tab menu or the Sheet menu
  — or with `grind sheet hide-sheet`. The last sheet shown stays shown.
- Freeze Rows and Columns, in every window's menu, keeps the rows above the active cell and the
  columns left of it in place, and unfreezes a sheet that has a freeze; `grind sheet freeze B2`
  does the same, and `A1` unfreezes.

### Fixes

- A checkbox in a column to the right of everything else on its sheet, or on a sheet with nothing
  else, can be saved: it used to stop the save with an error.
- A chart in a `.fods` file LibreOffice wrote, saved by grind as `.ods`, is still there when
  LibreOffice opens it; it used to be gone.
- Inside an array formula or SUMPRODUCT, a comparison counts as 1 or 0, as in LibreOffice:
  `{=SUM(A1:A4>2)}` is how many cells are over 2, where it used to be 0.
- A sum, maximum or count inside SUMPRODUCT, MATCH or another function that works on arrays
  covers the whole array, as LibreOffice does: `=SUMPRODUCT(SUM(A1:A4*2))` is twice the column's
  total rather than twice one cell of it.
- On the Mac, Go To reaches a cell far past the end of what is filled in.
- PRODUCT, and SUBTOTAL's product, of cells with no numbers in them is 0, as in LibreOffice and
  Excel, where it used to be 1.
- A spreadsheet's language is no longer guessed from a column of codes: a sheet listing `en`
  and `de` many times over is checked as English when its sentences are, not as Spanish.
- In the GNOME spreadsheet window a row of wrapped text set larger or smaller than usual is as
  tall as its lines, no longer a third taller, and chart labels are measured at the size drawn.
- Saving a large spreadsheet after fitting or resizing many of its rows takes seconds rather
  than minutes, when another program wrote the file without line breaks.

## 0.4.2 — 2026-12-03

### Changes

- `grind meta` prints and sets a document's title, subject, description, keywords and author;
  `--author` on its own writes your name, the one `grind identity --name` remembers or else your
  account's full name.
- Anonymous saving: `--anonymous` on any command, or `grind identity anonymous` for every save in
  every window, writes no name, no time and no printer, and takes out the authors, dates,
  editing time, template path and printer a file already carries.
- A PDF carries the document's title, author, subject, keywords and creation date, and an
  anonymous export none of the author and a fixed date. `export-pdf --title` now names a PDF
  only when the document has no title of its own.
- Every PDF is PDF/A-2b, the archival form, and a character no font has prints as an empty box.

## 0.4.1 — 2026-11-29

### Changes

- `grind-sheet-gtk --version` and `grind-text-gtk --version` print the version and the commit the
  window was built from, as the other programs do.

### Fixes

- The Flatpaks' About no longer says they were built from a dirty git tree: they are built from
  the release's commit with nothing changed, as every other download is.

## 0.4.0 — 2026-11-29

### Changes

- The GNOME spreadsheet and word processor come as Flatpaks too, attached to every release: an
  alternative to the `.deb` and `.rpm` packages on any Linux desktop with Flatpak, and the way to
  install them on Fedora Silverblue and the other atomic desktops. One command installs both for
  your user, without root, and keeps them up to date, checking daily for a new release:
      curl -fsSL https://raw.githubusercontent.com/fwilhe2/grind/main/scripts/flatpak-update.sh | bash -s -- --timer
  Without `--timer` it installs or upgrades once; `--remove` takes them away again. By hand:
  `flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo`
  for the GNOME runtime they run on, then `flatpak install --user` each of the release's two
  `.flatpak` files. Both appear in the application menu as Sheet and Text, share your settings and
  personal dictionary with the `grind` command, and open documents anywhere in your home folder.
- The user guide comes with every window: *User Guide* (F1) in the GNOME menu and on Windows'
  Help menu, Help ▸ Grind Help (⌘?) on the Mac, *User guide* in the browser's palette and
  `:guide` in the terminal. It opens read-only; `grind user-guide guide.fodt` writes a copy.
- A text document can have a table of contents: `grind text contents report.fodt p3` puts one
  before the third paragraph, listing the headings with the pages they are on, each entry a
  link to its heading, and `grind text contents report.fodt` brings it up to date. LibreOffice
  shows and updates it as its own. An exported PDF, a preview and `grind text pages` always use
  the right page numbers.
- The GNOME word processor shows the document's outline in a pane beside the page: the section
  you are in is marked, and a click goes to a heading. The button at the left of the header bar,
  F9 or Ctrl+Shift+O shows and hides it. The user guide opens without spelling marks.
- A picture's caption is printed the way it is formatted, so an italic caption prints in italics,
  and a Markdown export leaves a table of contents out.
- Links in an exported PDF can be clicked: a table of contents entry or a link to a bookmark
  goes to its page, and a web or mail address opens.
- A chart can run the other way round: *Reverse Order* in the chart dialog, `--reversed` on
  `grind sheet chart-add` and `chart-edit`, or the word `reversed` in *Change Chart*. A table
  that lists its dates newest first, like a bank statement, is charted oldest to newest from
  left to right on its own.
- Rows and columns can be inserted and deleted, with every formula and name still reading the
  same cells: a range grows over new rows or columns, and a reference to a deleted cell becomes
  `#REF!`. A filter, a merge and a conditional format move with them. In every window — the
  cell menu in GNOME, Sheet on Windows, Edit on the Mac, the browser's palette,
  `:insert-rows`, `:delete-rows`, `:insert-cols` and `:delete-cols` in the terminal — and as
  `grind sheet insert-rows`, `delete-rows`, `insert-cols` and `delete-cols`. Sheets with
  checkboxes or charts are not supported yet.
- A date typed as `2026-01-31`, a time as `12:30` or a share as `50%` is a date, a time or a
  percentage rather than text, and shows as typed; a `'` in front still keeps it text. Editing
  a per-cent cell starts from `50%` rather than `0.5`.
- *Paste Transposed* turns the rows on the clipboard into columns as they land, in the
  GNOME window, and `grind sheet paste --transpose` does the same.
- *Paste Special* in the GNOME window's cell menu, and `grind sheet paste --op multiply` (or
  `add`, `subtract`, `divide`), combine the pasted numbers with the cells under them:
  `B2:B20 1.05 --op multiply` raises every price by five per cent, wrapping a formula as
  `=(…)*1.05`.
- Double-clicking the fill handle in the GNOME window fills down as far as the column beside
  the selection goes.
- Checking a spreadsheet warns about a number written with its unit as text — `500 USD`,
  `3 kg`, `€12` — among numbers, which arithmetic over the column would skip.
- Dragging a selection's fill handle continues what it starts: `1, 2` goes on as `3, 4, 5`,
  a date steps by a day, and dates a month apart or on months' last days go on by months.
  New cells take the format and style of the cells they continue, and the whole drag is one
  undo step. `grind sheet extend` does the same from the command line.
- F4 cycles the `$` markers of a reference while typing a formula in every spreadsheet
  window, not only on GNOME.
- A number format that shows figures in thousands or millions (`#,##0,` in Excel, a display
  factor in ODF) shows them that way instead of in full, in every window, in `TEXT` and in
  files saved again.

### Fixes

- Opening a document from the file manager while a GNOME window of grind is already open opens
  it, in a window of its own, instead of only bringing the open window forward; and Open in Text
  or Open in Sheet works when the other window is already running.
- Links in text documents, and code blocks imported from Markdown, are written as the
  OpenDocument standard requires; before, a strict validator rejected both.
- A bulleted or numbered item in a document grind wrote itself lines its wrapped lines up with
  its text, on screen and in the PDF, instead of starting them under the bullet.
- The GNOME window's formula bar and status bar follow an edit that changes the selected
  cells without moving the selection — clearing them, Paste Special, inserting or deleting
  rows — instead of showing what they held before.
- A Word document no longer gains an empty line at every section break that starts a new page,
  which could push what follows onto a page of its own.
- A paragraph set to stay with the next one no longer moves to a page of its own, leaving a
  blank page, when the next one starts a new page anyway.
- A table of contents from Word lines its entries' text up after the section number again,
  instead of pushing it to the right with a row of dots.
- A table in a header or footer prints as a table, its cells side by side, rather than one
  cell under another taking room from every page.

## 0.3.0 — 2026-11-28

### Changes

- The spreadsheet, the word processor and every Linux package now come for 64-bit Arm too
  (`arm64` `.deb`, `aarch64` `.rpm`).
- An Ansible role installs the latest released desktop apps and the `grind` command on
  Debian, Ubuntu, Fedora, RHEL and openSUSE, and upgrades them when a new release comes out
  (`ansible-galaxy collection install 'git+https://github.com/fwilhe2/grind.git#/packaging/ansible,main'`).
- The browser version works on a phone: the bars scroll sideways, a finger scrolls the
  spreadsheet and two fingers zoom it, a second tap on a cell edits it, and the text page fits
  the screen and takes the phone's keyboard.
- `grind calc --open` reads a tape saved with `--save` back into the scratch calculator,
  even after LibreOffice opened and saved it, and adds the lines given after it; `:open` does
  the same at the interactive tape. A spreadsheet that is not a saved tape is refused with
  what makes it not one. Every window's scratch calculator opens one too (*Open Tape…*, or
  `:open` in the terminal version), and Undo brings back the lines it replaced.
- A Windows installer, `grind-X.Y.Z-x86_64.msi`: Grind in the Start menu and in *Open with*,
  `grind` and `grind-tui` on your `PATH`, for you alone and without an administrator. The next
  release's installer updates it in place, and *Installed apps* removes all of it.
- Homebrew installs grind on macOS and Linux and `brew upgrade` keeps it current:
  `brew install fwilhe2/grind/grind` for the `grind` command and `grind-tui`,
  `brew install --cask fwilhe2/grind/grind-app` for the Mac app.
- A GitHub Action puts the `grind` command on the path of a workflow, on Linux, macOS and
  Windows, x64 and Arm, the latest release or a pinned one: `uses: fwilhe2/grind@main`.
- More of Excel's functions recalculate instead of showing `#NAME?`: `RANK.EQ`, `RANK.AVG`,
  `PERCENTILE.INC`, `PERCENTILE.EXC`, `QUARTILE.INC`, `QUARTILE.EXC`, `MODE.SNGL`,
  `PERCENTRANK.INC`, `PERCENTRANK.EXC`, `FORECAST.LINEAR`, `NORM.DIST`, `NORM.INV`, `NORM.S.INV`,
  `CEILING.PRECISE`, `ISO.CEILING`, `FLOOR.PRECISE`, `CEILING.MATH` and `FLOOR.MATH`; and the
  normal distribution in ODF's own names, `NORMDIST`, `NORMINV`, `LEGACY.NORMSDIST` and
  `STANDARDIZE`.
- The scratch calculator takes currencies without their symbol: `1200 eur`, `EUR 1200` or `$5`
  show as `1,200.00 €` and `$5.00`, and the result of a calculation keeps the currency
  (`net * 19%` is euros, `net / net` a plain number). Adding euros to dollars is refused. A
  percentage shows as `19%`, and a tape saved as a spreadsheet formats every cell the same way.
- `grind-sheet-gtk --tape-from lines.txt` opens the scratch calculator with a file's lines typed
  in.
- Dates: `DAYS`, `DAYS360`, `DATEDIF` and `YEARFRAC`, and Excel's `WORKDAY.INTL` and
  `NETWORKDAYS.INTL` for a working week that is not Monday to Friday.
- `ROMAN`, `BASE`, `DECIMAL` and the binary, octal and hexadecimal conversions (`DEC2HEX`,
  `HEX2DEC`, `BIN2DEC` and the rest); `NUMBERVALUE`, `CLEAN`, `AVERAGEA`, `MAXA`, `MINA`,
  `SHEET`, `SHEETS`, `DB`, `XNPV`, `XIRR`, `RAND` and `RANDBETWEEN`.

### Fixes

- A span of tape lines, `SUM(#1:#3)`, is shown as typed rather than as `[.B1]:[.B3]`, and saved
  as one range even when its first line has a name.
- Zooming the spreadsheet in the browser (Ctrl+wheel, Ctrl+plus and minus) changes the size the
  cells are drawn at again, not only how many fit.
- `PERCENTRANK` rounds to significant digits, as LibreOffice does: a small rank such as 0.00333
  no longer comes out as 0.003.

## 0.2.0 — 2026-11-26

### Changes

- `grind calc`, a scratch calculator: type formulas line by line, refer to an
  earlier line as `#3` or name one as `vat = 0.19`, and save the lines as a spreadsheet with
  `--save`. Numbers follow `--locale`. In the terminal version it is `grind-tui --tape`, or
  `:tape`; in the spreadsheet window, the calculator button in the header bar or *Scratch
  Calculator* in the menu, with *Open as Spreadsheet* to carry on in a sheet; in the browser,
  the calculator button over a spreadsheet, or *Scratch calculator* in Ctrl+K; on Windows,
  *Data ▸ Scratch Calculator…*; on a Mac, *Edit ▸ Scratch Calculator…*.
- The scratch calculator in the browser, on Windows and on a Mac is a notebook: type a line,
  press Enter, and the next one is ready; Enter on an earlier line opens a new one under it, the
  arrow keys move between lines, and Backspace in an empty line removes it.
- The scratch calculator completes as you type: Tab takes the names your lines define, offered
  first with their values, and the functions. A name the tape knows is coloured apart from a
  misspelt one. In every window and in the terminal.
- `grind sheet extract`, and *Extract a Number into a Named Cell…* in the spreadsheet window,
  move a number out of a formula into a named input cell, and have the formula use the name
  instead.
- Excel's newer functions recalculate instead of showing `#NAME?`: `IFS`, `SWITCH`, `CONCAT`,
  `TEXTJOIN`, `XLOOKUP`, `XMATCH`, `STDEV.S`, `STDEV.P`, `VAR.S` and `VAR.P`.
- Statistics: `PERCENTILE`, `QUARTILE`, `MODE`, `PERCENTRANK`, `CORREL`, `PEARSON`, `RSQ`, `SLOPE`,
  `INTERCEPT`, `FORECAST`, `SUMSQ`, `DEVSQ`, `AVEDEV`, `GEOMEAN`, `HARMEAN`, `COMBIN` and `PERMUT`.
- `TEXT`: a number or a date spelled in a format code such as `#,##0.00` or `dd.mm.yyyy`.
- `LOOKUP`, `ISEVEN`, `ISODD`, `ISREF`, `ISFORMULA`, `FORMULA` (Excel's `FORMULATEXT`),
  `ERROR.TYPE`, `CHAR`, `CODE`, `UNICHAR` and `UNICODE`.
- `OFFSET` and `INDIRECT`: a reference moved and resized, and a reference spelled as text — with
  `.` or Excel's `!` before a sheet, a defined name, or in R1C1 style.
- Four more spreadsheet functions: `FIXED`, `LEGACY.NORMSINV`, and Excel's `NORM.S.DIST` and
  `GAMMA.DIST`, so workbooks that simulate with the normal and gamma distributions recalculate
  instead of turning into errors.
- Importing an Excel workbook keeps a one-cell array formula as a formula when it computes the
  same as an ordinary one, instead of freezing it to its saved value.
- Area charts: offered beside bar, line and pie wherever a chart is inserted or changed, and
  drawn as LibreOffice draws them — stacked bands, with lines over them.
- Charts LibreOffice anchors to a cell are shown; they used to be invisible in grind.
- Stacked bar and line charts are drawn stacked; they used to be drawn side by side.
- A formula whose saved result was rounded to ten digits no longer counts as out of date: editing
  such a workbook no longer warns about thousands of formulas, and recalculating leaves them be.
- Importing an Excel workbook brings its charts along — bar, line, pie and area, stacked or not,
  with a line over bars or areas — placed where they were, drawn from the workbook's cells, and
  with their series' names even where the workbook gives a name as text rather than a cell, and
  their colours, theme colours included. A 3D chart comes in as its flat kind.

### Fixes

- Formulas in a spreadsheet grind saved open as formulas in current LibreOffice, rather than as
  `Err:510` in every formula cell.
- A date format that shows the day of the week names the right day; every day but Sunday was
  shown as the day before.
- `MATCH` searches an array as well as a range, so `MATCH(TRUE(); INDEX(B1:B9>15; 0); 0)` finds
  the first row over 15 instead of failing; `INDEX` picks a row or column of an array inside one.
- `INDEX` over a range gives back a cell, row or column you can use as a range, so
  `MAX(A2:INDEX(A2:A99; B1))` and `SUM(INDEX(A1:C9; 0; 2))` work instead of showing `#VALUE!`.

## 0.1.1 — 2026-11-21

### Fixes

- The Linux packages now install on Debian 13 and Ubuntu 24.04, and on other distributions
  of the same age. 0.1.0's needed a newer system C library than they have.

## 0.1.0 — 2026-11-21

This is the first release with the initial feature set.
