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

- `ARABIC` reads a Roman numeral: `=ARABIC("MCMIII")` is 1903. It was `#NAME?`.

### Fixes

- A numbered list in a Markdown file counts on past a paragraph, code block or table inside one of its items, also when saved as ODF. It started again at 1.
- The second paragraph of a list item in a Markdown file is indented with its item, also when saved as ODF.
- `<br>` in a table of a Markdown file is a line break, not the letters `<br>`, and a line break in a table cell is exported as one.
- HTML, a comment or a missing picture written over two lines of a Markdown file is exported from ODF as it was. Each time, a backslash was added at the line's end.
- Code or a table between two nested list items is exported to Markdown inside the list, so the items after it keep their level and number.
- Two numbered lists after each other stay two when exported as Markdown, and a number that jumps is kept.
- The address of a link with brackets or spaces in it is exported to Markdown as it is.
- In the terminal, the chosen line of the tape can be read in a light theme too.
- In the browser, the arrow on a filter's button is in the middle of the button, and shows on a dark heading too.

## 0.12.3 — 2027-01-01

### Changes

- `grind sheet sort --order C=Ratings` sorts a column of words in the order a list of cells gives, such as slow, usable,
  good, excellent. Words that are not in the list come after those that are.
- The list behind a filter's button shows the values in the order of the column's own list, where its cells may only hold
  values from one.

### Fixes

- The Flatpak commands on the release page install the spreadsheet and the word processor one after the other; the single
  command for both failed with "Too many arguments".
- `flatpak list` and the software centres show the version of the installed Flatpaks instead of 0.0.0.

## 0.12.2 — 2027-01-01

### Changes

- One link downloads the newest release for good:
  `https://github.com/fwilhe2/grind/releases/latest/download/grind-x86_64.msi` for Windows, and in its place `Grind.pkg`
  for the Mac, `grind-sheet-gtk_amd64.deb` and `grind-text-gtk_amd64.deb` for Debian and Ubuntu,
  `grind-sheet-gtk.x86_64.rpm` and `grind-text-gtk.x86_64.rpm` for Fedora.

## 0.12.1 — 2027-01-01

### Changes

- A picture put into a Markdown file from the file's own folder, or a folder in it, is linked where it is. It was copied
  into a folder of its own. A picture from anywhere else is still copied there, and the browser, which is not told where a
  picture is, still puts it into the file.

### Fixes

- On Windows, the title bar and the taskbar show grind's icon instead of a blank window's.
- Pictures side by side in a table are as wide as their columns, in LibreOffice too. A picture from a Markdown file was
  a thumbnail there, a picture put into a cell was as wide as the page, and text and rows ran over both.

## 0.12.0 — 2026-12-30

### Breaking changes

- A date typed or pasted the way people write it is a date: `30.12.2026`, `12/30/2026` and `2026/12/30` all show as
  `2026-12-30`. Where `1/5/2026` could be two days, the document's language decides and a message names the other one;
  in a paste, the other dates of the column decide. A script that wants the text back uses `grind sheet set --text`.
- A whole number with more digits than a number can keep, such as `12345678901234567890`, stays text, typed, pasted or
  imported, and a message says so. One button makes it a number all the same.
- A date that does not exist, such as `2026-02-30`, is text and no longer 2 March, and in a formula it is an error.
- Numbers that differ only by a rounding error are equal, as in LibreOffice: `=0.1+0.2=0.3` is TRUE, and `=0.1+0.2-0.3`
  is 0. `COUNTIF`, `SUMIF`, `MATCH`, `VLOOKUP`, `XLOOKUP`, `SWITCH` and their like follow. A formula that relied on such
  a difference gives another answer; to compare more loosely or strictly, compare the size of the difference yourself.
- `TODAY` and `NOW` give the date and time where the computer is, not in UTC. For UTC as before, run grind with `TZ=UTC`
  on Linux and the Mac. As a WASI component grind has no time zone to ask for and stays at UTC.
- `grind text kind` takes *Title* and *Subtitle* off the paragraph it changes, as every window does. To keep one, set
  it again afterwards with `grind text style --style Title`.
- `grind text image` goes by what is in the file, not by its name, and refuses a file that is no picture. For a picture
  in a format it does not know, name the type with `--mime`.

### Changes

- Ctrl+; enters today's date, and it stays that date. While a cell is being edited it goes in at the cursor. It is
  *Insert Today's Date* in the menus, `:today` in the terminal and `grind sheet set book.ods A1 --today` on the command
  line.
- *Pick a Date…* opens a calendar for the active cell, and so does Alt+Down on a cell that holds a date; `:date` in the
  terminal.
- A date with a two-digit year, `30.12.26`, stays text, with a button that makes it a date.
- A whole number of sixteen digits shows and is edited with all of them, not as `1.23456789012346E+15`.
- Choosing a heading, *Paragraph* or *Title* changes every selected paragraph in every window, not only the one the
  cursor is in, and one undo takes it back. `grind text kind` takes a range too, such as `p3:p7`.
- Saving a new document on Linux, Windows or the Mac suggests its title as the file name, or else what it begins with,
  as in the browser.

### Fixes

- `=TODAY()` and `=NOW()` no longer stop the browser window from working.
- `MOD` is right for large whole numbers: `=MOD(1E17;3)` is 1, not 0. With fractions, a remainder that is only a
  rounding error is 0, so `=MOD(0.3;0.1)` is 0 as `=MOD(1;0.1)` already was.
- `SUM`, `AVERAGE` and every other function that adds up keep small amounts beside large ones: `=SUM(1E16;1;-1E16)` is
  1, not 0, and ten times 0.1 is exactly 1.
- `ISODD` and `ISEVEN` are right for numbers of twenty digits and more.
- *Fill Down* and *Fill Right* over several columns or rows are one undo step, not one for each.
- Ctrl+D or Ctrl+R with a single cell selected on Linux no longer overwrites the cell beside it: it asks for a larger
  selection, as in the other windows.
- Making a paragraph a heading in the browser no longer takes off a style of the document's own.
- *Page Setup* on Windows, on the Mac and in the browser no longer makes margins that differ all the same when nothing
  is changed in it.
- *Freeze Rows and Columns* with the cursor in A1 says why nothing is frozen.
- *Un-nest* in the browser makes a list item of the first level a paragraph again, as Shift+Tab does.
- TRUE, FALSE and errors are centred in the terminal, and in a merged cell in the browser, as in the other windows.
- `:eval` in the terminal reads a formula without its `=` too: `:eval A1*2`.
- A picture inserted on Windows or Linux is saved as what it is even when its file has the wrong extension, and a file
  that is no picture is refused.
- *Replace* in a spreadsheet on Windows and the Mac says how many cells changed even when it could not recalculate, and
  on the Mac it says when no cell holds the word.
- A date fits a column of the usual width on the Mac instead of showing as `########`.

## 0.11.2 — 2026-12-30

### Changes

- **Data bars** put a bar behind each number, as long as the number is large, so that a column can be compared at a glance:
  - *Data Bars…* opens beside the cells, with each colour as a small picture of its bars, and every choice shows in the
    sheet at once. One cell of a table is enough for its whole column, without the heading and the totals, and each of
    several selected columns gets bars of its own.
  - Gradient or one colour, any colour, another one for negative numbers, with or without the number, and what the
    shortest and the longest bar stand for.
  - Every window and the terminal draw them, and so do print and PDF. In the terminal it is `:data-bar`; on the command
    line `grind sheet data-bar book.ods B2:B20`, with `--by-column` for each column by itself.
  - They are saved the way LibreOffice saves its own, so both show the same ones, and an Excel workbook's come along
    when it is opened.
- Opening a large file on the Mac no longer freezes the other windows: a small window says what is opening, and Cancel
  gives it up.
- The Windows and Mac apps and the browser no longer freeze while they recalculate a large spreadsheet: the status bar,
  the Mac's title bar or the browser's message line says how far it has got, and what you type meanwhile is done
  afterwards, in order.
- Opening a long text document in the browser no longer freezes the page while its pages are set.
- The Mac app no longer pauses shortly after each edit in a large document while it looks for problems to list in
  the sidebar.

### Fixes

- On Windows, emptying the field of *Accepted Entries…*, a link or a comment takes it away, and a long explanation above
  a field is shown whole.
- A conditional format added with grind also shows in LibreOffice when the file already has conditional formats made
  there, such as a data bar or a rule on another sheet. If one of yours is missing in LibreOffice, remove and add
  it again.
- A second conditional format on the same cells, made in LibreOffice, is drawn, and is no longer deleted when another
  one on the sheet is changed. A data bar, colour scale or icon set stays when its sheet is renamed.
- `grind build` no longer slows down sharply when a script formats many single cells or rows: 50,000 cells formatted one
  by one take 0.6 seconds instead of 5.
- Merging two people's changes to a text document keeps the change to a paragraph that was both moved and changed.
  It showed in the merged document but was missing from the saved file.

## 0.11.1 — 2026-12-28

### Changes

- There are samples for converting uploaded documents to PDF on Knative, Google Cloud Run, AWS Lambda and Azure
  Container Apps: a container file to build and what each platform needs to run it.
- Typing in a large spreadsheet is much faster: an edit recalculates only the formulas that depend on it. With
  50,000 formulas, every edit used to recalculate all of them. The first edit after opening a file still does.
- Saving a large spreadsheet after an edit takes about half as long, and opening one is about a quarter faster. Every
  check that nothing in the file is lost is still made.
- Every language setting is in one place: **Languages…** in every window opens the page of Preferences with the
  language of menus and messages, what spelling checks and what grammar checks. It replaces *Interface Language…*
  and the *Spelling Language* menus, and is `:languages` in the terminal. The status bar's picker still chooses the
  spelling language. A change to spelling or grammar in Preferences applies at once to the open document.
- The Windows app gives unsaved work back after a crash or a power cut, as the other clients do: it offers it at
  the next start, or when the file is opened again.
- Opening a large spreadsheet, Excel, Word or CSV file in the browser no longer freezes the page: a dialog says what
  is opening, and Cancel leaves everything as it was.
- A screen reader can read a spreadsheet in the browser: every cell with its row and column, the heading the column
  has, whether a formula made it, its comment and what is selected. A number too wide for its column is read in full,
  and what a formula being typed may be completed with is said.
- A screen reader can explore a spreadsheet in the Windows, GNOME and Mac apps: every cell with its row, its column and their
  headings, what it shows, whether a formula made it, its comment and what is selected.
- In the GNOME and Mac spreadsheets a screen reader also says the heading of the column or row you move to, and
  that a formula made the value.
- `grind-wasi --wasm` also runs a component that was compiled before, so its first run is as fast as the others.

### Fixes

- In the GNOME spreadsheet, going far past the cells in use, with Page Down or to an address, left the selected
  cell out of the window. The sheet now scrolls to it.
- In the browser with `grind serve`, renaming, saving or deleting a document right after another of
  these is no longer refused with “Still busy with the server” while the list of documents loads.
- In the Windows app, Ctrl+S while a cell is being typed stores the cell and saves. It did nothing. After saving
  that way the title no longer says that the document has unsaved changes.
- In the Windows app, closing the window, starting a new document or opening another in the middle of typing
  the first change into a cell lost what was typed without asking. It now asks whether to save.
- In the GNOME spreadsheet, closing the window or opening another document in the middle of typing the first change
  into a cell lost what was typed without asking. It now asks. Ctrl+S in the middle of typing now saves the cell too.
- In the browser, leaving the page in the middle of typing the first change into a cell lost what was typed without
  asking. The browser now asks.
- On the Mac, saving, closing or quitting in the middle of typing a cell left out what was typed. It is now stored
  first. A formula that cannot be read keeps the window open.
- Undo and redo in a text document put the caret where the text changed. After a redo it could stand one letter
  short of the end.

## 0.11.0 — 2026-12-28

### Breaking changes

- An entry that a spreadsheet's own validation rules do not accept is refused, with the rule's
  message, or let in with a remark where the rule asks for that. It went in without a word. This holds
  in every window, in the terminal and for `grind sheet set`, so a script that types such a value now
  fails: paste it with `grind sheet paste`, or take the rule away with `grind sheet validate book.ods
  B2:B9 --clear`. What cells already hold stays, and a cell can always be emptied.
- On a system set to German, the command line answers in German: its help, and messages such as the one
  about a file it cannot read. A script that reads those sentences sets `GRIND_LANGUAGE=en`. What
  `--format json` prints, exit statuses, commands and options are the same in every language.
- Importing a damaged Excel or Word file says that part of it is damaged, and with `--strict` it fails. A
  sheet that could not be read came in empty, without a word. Without `--strict`, what can be read is
  still kept.
- Changing a filter is refused when it also hides rows by something grind does not read, such as a colour
  or part of a text; grind names the column. That condition was dropped from the file without a word. Clear
  that column's filter first, or the whole filter with `grind sheet filter book.ods --clear A1`.
  `grind lint` lists such filters.
- Merging cells over the start of an array formula is refused. It was accepted, and the saved file no
  longer had the array. Take the array away first, or merge beside it.
- In a plain-text `.grind` spreadsheet, a `style` or `format` line covers at most 65,536 cells, and
  every address has to be on the sheet. Such a file is refused, naming the line; it could use up the
  computer's memory, also while you typed a range in an editor. Split a line that covers more into
  several. Files that grind writes keep to this by themselves.
- A Markdown document is shown in one continuous column, as wide as the window up to a comfortable line
  length. It was laid out on A4 pages. Page setup and print preview are gone from its windows; printing it
  and exporting it as a PDF still make pages.

### Changes

- grind speaks German: every window, the browser, the terminal and the command line. They follow the
  system's language, or the browser's. **Preferences**, or `grind settings set language de` or `en`,
  chooses one. The names and descriptions of functions are still in English.
- Filters are quicker to set, in every window and in the terminal:
  - Type in a filter's list to find a value: `cafe` lists every value with it, ticked, and Enter shows
    those rows. Capitals and accents make no difference, and values that only come close follow unticked.
    *Add to what is shown* keeps the values you picked before. In the terminal it is `:filter cafe`, for the
    cursor's column.
  - Numbers, amounts and dates take a condition: `> 5000`, `> 1000 < 5000` for what lies between, or
    `> 2026-01-01`. A new row that fits shows by itself. In the terminal it is `:filter > 5000`, and on the
    command line `grind sheet filter book.ods A1:F90 'C>5000'`. Such conditions in OpenDocument files and
    Excel workbooks are read, where they were ignored or dropped.
  - On a Mac the list stays open while you tick, until you choose Apply. On Windows, the button of a filtered
    column is drawn in the accent colour.
- Spreadsheet cells can have comments, links and rules for what they accept, in every window, in the
  terminal and on the command line. Importing an Excel workbook keeps all three, where it dropped them.
  - **Comments**: a cell with one has a small purple triangle in its top right corner, and selecting it
    shows the comment. **Comment on This Cell…**, `:comment` in the terminal or `grind sheet comment` adds,
    changes or removes it. Of a comment thread in Excel, the first comment is kept and the replies are
    counted as lost.
  - **Links**: Ctrl+click (⌘+click on the Mac) or **Open Link** goes to a cell of the spreadsheet, or opens a
    web or mail address. Other addresses are not opened. **Link This Cell…**, `:link` or `grind sheet link`
    puts one there. The terminal's `:follow` goes to a cell and prints any other address. Only text can carry
    a link, so a link on a number or a formula in Excel is counted as lost.
  - **Accepted entries**: an entry from a list, a number, a date, a time or a length of text within bounds,
    set with **Accepted Entries…**, `:accept` or `grind sheet validate`, which also takes a formula and
    messages of your own. A cell with a list offers it: with the button beside it, with Alt+↓ (Option+↓ on a
    Mac), or with `:choose`. An entry that is refused stays open to be corrected.
- In the Linux windows and the terminal, a crash or a power cut no longer takes your unsaved work with it.
  The next start offers it, and you go on with it or discard it. It is kept apart from the document,
  readable by you alone; the document is still written only when you save. The Windows window does not do
  this yet.
- Running grind unattended is easier:
  - One command exports an Excel workbook, `grind sheet export-csv` or `export-pdf`, or a Word document,
    `grind text export-pdf` or `export-md`. It had to be imported into a file first. What did not come
    across is said as a warning, or with `--strict` fails the command.
  - `grind-wasi`, which runs grind in a sandbox, can stop a run that takes too long or too much memory:
    `--timeout` in seconds and `--memory` in megabytes.
  - The sandboxed command is also published as `ghcr.io/fwilhe2/grind-wasi`, for tools that fetch
    WebAssembly components from a registry.
  - Samples to copy convert a folder of documents to PDF and CSV, on your computer, on GitHub or on GitLab.
    Others handle documents from strangers in the sandbox: a folder of them, uploads to a small service, and
    pull requests on GitHub.
- A document whose file ends in the middle, as after a broken download or on a full disk, opens with
  its beginning and says so, in every window and on the command line. It opened without a word, or
  not at all, and a text document saved from it was still broken.
- One edit can cover a whole column, 1,048,576 cells. Sorting, pasting, clearing, formatting and
  importing or opening a CSV file stopped at 65,536. Edits of tens of thousands of cells take less time or
  memory.
- Every window offers 39 currencies by name, the euro, dollar and pound first, and the terminal's
  `:format currency` takes any currency code, such as `chf`. A currency brings its own decimals: an
  amount in yen has none.
- The spelling language on the status bar says that it is that, as in `Spelling: DE`. It was a flag,
  or `DE` alone, which looked like the language of the window.
- When a document cannot be saved because an edit would lose something in it, the message says what in plain
  words, such as text boxes, bookmarks or form fields. It listed names out of the file's XML.
- The command palette ignores accents: `loschen` finds *Löschen*.
- In the Linux window, an imported Word document goes by its own name until you save it, and Save
  offers that name. It was called Untitled.

### Fixes

- In a filtered table, only the rows that show are changed or counted:
  - Copying, cutting, deleting, filling and formatting a selection leave the hidden rows alone. Copy brought
    them along, and Cut and Delete emptied them without a word. Rows you hid by hand are still part of a
    selection.
  - Pasting fills the rows that show, one after the other, as do Paste Special and pasted formatting. It
    wrote over rows nobody saw. `grind sheet paste` still fills exactly the cells it is given.
  - The sum, count and average of a selection leave the hidden rows out, and the total they insert is a
    `SUBTOTAL`.
- Unticking one value in a filter's list hid other rows too when the column held more than 500 different
  values: every value there was no room for went with it. The list now says how many more there are.
- On Windows a filter's list is in the order a sort puts it, so 20 comes before 1,000.
- Typing an address such as `C4` into the name box goes there on every sheet. On any sheet but the
  first it did nothing, or went to the first sheet in the browser and with `:C4` in the terminal.
- In the Linux window, the cells a formula reads are outlined on every sheet while you edit it, and a
  number can be extracted into a cell on every sheet. Both worked on the first sheet only.
- Sorting a list keeps the links in its cells. Every cell that moved lost its link.
- The terminal and the Windows window stay responsive while they open a large document, and you can cancel
  it and go back to the document that was open. They froze until the document was there. The terminal also
  stays responsive while it recalculates a large spreadsheet, and does afterwards what you type meanwhile.
- In the terminal, `:open` on a damaged file says what is wrong and keeps the document that was open.
  It ended the program, and with `:open!` any unsaved changes were lost.
- Files that froze grind, or used up the computer's memory, open:
  - A text document or Markdown file with one very long paragraph of many small pieces, as a log or a
    generated file can have. A 48 kB paragraph took seven seconds.
  - A damaged WMF or EMF picture, or one with a part drawn very far outside it. Such a picture is a grey box.
  - A spreadsheet with an array formula over a whole sheet, or over millions of cells. Past two million
    cells, only the first cell of such a formula is calculated, and the others keep what the file says.
- A formula with an absurdly large number in it, such as `=FACT(2147483648)`, answers at once. Some
  counted for minutes, and `=BASE(2;2;1E18)` ended the program. Dates far outside the calendar are
  `#NUM!` in `WORKDAY`, `NETWORKDAYS`, `DAYS360`, `DATEDIF` and `YEARFRAC`.
- A CSV pasted or imported over part of an array formula is refused without changing anything. Its
  dates had already formatted the cells, and undo did not take that back.
- Documents written by hand or by a script can be edited like any other:
  - With spaces or line breaks around the `=` of an attribute. Some edits, such as making a cell bold or
    freezing a row, were refused.
  - With namespaces for formatting that are missing or go by other names. Formatting a cell or hiding a sheet
    lost what else its style says, such as cell protection.
- A text document with a table column narrower than a hundredth of a percent of the table can be written
  as a plain-text `.grind` file that opens again.
- `grind diff` says when rows or columns were frozen, a sheet was hidden or shown, or what a sheet prints
  was changed. It said that nothing had changed.
- `grind merge` brings over the print ranges, the repeated rows and columns and the page breaks that one
  version changed. It asked which version to keep.
- `grind serve` keeps answering everybody:
  - Nobody waits while somebody else's save is put into the history. A slow git hook, or one that never
    ended, stopped the page for all. A git that takes longer than 30 seconds is stopped: the document is
    saved, the page says that the history is behind, and the next save catches up.
  - More than 128 uploads that hang unfinished, over a bad connection for example, no longer silence it.
  - The list of a large library appears faster: documents that have not changed are not read again.

## 0.10.0 — 2026-12-25

### Breaking changes

- A `grind` command no longer writes to a document that somebody has open in the browser from
  `grind serve`: it says where the document is open, changes nothing and fails. A script that edits
  a served folder can now stop there. Close the document in the browser, or stop that server, and
  run it again.

### Changes

- Spreadsheets can be printed and exported as PDF: in every window, in the terminal (`:print`,
  `:pdf`), and with `grind sheet export-pdf`.
  - They come out on the pages the file asks for, as LibreOffice prints them: print ranges, repeated
    rows and columns, page breaks, scaling to a number of pages, headers and footers.
  - *Print Only the Selection* leaves the rest of a sheet off the paper, and *Repeat Rows on Every
    Page* puts the heading row at the top of each. On the command line they are
    `grind sheet print-range` and `grind sheet print-repeat`.
  - On Windows and the Mac, printing a spreadsheet has not been tried on a real machine yet. Look at
    the preview or the PDF before you print something that matters.
- `grind merge` puts two people's changes to one document together: cell by cell in a spreadsheet,
  paragraph by paragraph in a text document. Where both changed the same thing, it lists both
  versions and writes nothing until you say whose to take. Git can use it to merge documents.
- `grind serve` is made for several people and many documents:
  - Two people can work in one document. Whoever saves second no longer has to choose between the
    two versions: both are saved together, and the page asks only where both changed the same cell
    or paragraph. A page also shows what somebody else saved without being reloaded.
  - Behind a login, *Earlier versions…* says who saved each version. Start the server with
    `--user-header` and the name of the header the login's proxy sets.
  - A field above the documents searches the text of all of them, and a click on a place opens the
    document there. `grind search ~/Documents ferry` does it on the command line.
  - *Check every document* lists the problems in all the documents of the folder, and a click on one
    opens the document there.
- A small script on every release, `grind-wasi`, downloads the sandboxed `grind` and runs it as
  easily as a container: `grind-wasi info book.ods`.

### Fixes

- The word processor on Linux stays responsive while it opens a large document, and says that it is
  opening. The window froze until the document was there.
- In the word processor on Linux, a Markdown file opened from the window no longer counts as changed
  before you changed anything.
- In the word processor, a document can be saved after a row or column is deleted from a table with
  a heading row. The save was refused.
- In a spreadsheet that repeats rows or columns on every printed page, a column can be made wider
  and the document still saved. Rows inserted above move the repeated rows, the print ranges and
  the page breaks along with their cells.
- Updating a table of contents leaves what follows it in its place, even something grind does not
  show. It ended up in front of the table in the saved file.
- In a spreadsheet with everything below or beside the table hidden, those rows and columns stay
  hidden in the saved file after you set a filter or change a column.

## 0.9.0 — 2026-12-23

### Breaking changes

- In the word processor on Linux, Ctrl+Shift+P opens *Find a Command* and Print Preview is on
  Ctrl+Shift+O, as in LibreOffice Writer. The outline, which had that key, is on F9 alone.
- On Windows, *Delete Rows* and *Delete Columns* moved from the Sheet menu to
  Format ▸ Rows and Columns.
- For scripts that talk to `grind serve`: the name in a rename is now the whole path, so a name
  without its folder moves the document to the top.

### Changes

- Tables in a text document can be reshaped, in every window with the mouse or a right click in the
  table:
  - Rows and columns are inserted and deleted with the spreadsheet's commands, *Insert Rows Above*,
    *Delete Columns* and the rest. New ones look like their neighbours, and the table keeps its
    width. A document with a table that calculates refuses this.
  - Cells are merged and unmerged: select them and choose *Merge Cells*.
  - Dragging the edge between two columns makes them wider or narrower, and *Equal Column Widths*
    makes them alike.
  - *Repeat Header Row* puts the first row at the top of every page the table goes on over.
  - The terminal has `:insert-rows`, `:merge`, `:column-width`, `:header-row` and the like, and the
    command line `grind text table-insert`, `table-delete`, `table-merge`, `table-width` and
    `table-header`.
- A chart's value axis can start and end where you say, and can be logarithmic: in the chart dialog
  on Linux, in words elsewhere (`y-min=90 y-max=auto y-log`), with `--y-min`, `--y-max` and
  `--y-log` on the command line, and `.y_min(90)` in a script. Charts in OpenDocument and Excel
  files that say so are drawn that way.
- A chart can be saved as a picture, SVG or PNG: *Export Chart…* on its right-click menu, *Save the
  chart as…* in the browser, `:chart export` in the terminal and `grind sheet chart-export` on the
  command line.
- Two number formats are new in every program. *Duration* counts past a day (`37:30:00`, where a
  time shows `13:30:00`), and *Fraction* shows `3 1/2`, which you can then type as well. Excel's
  `[h]:mm` and `# ?/?` arrive with the formatting they had, and `TEXT` understands both.
- The word processor on Linux has an Insert button (+) for a picture, a table, a link or a note, a
  View menu, and *Find a Command*, which searches every command and lists the ones you ran last
  first; Ctrl+Shift+P opens it in the spreadsheet too. Right-click a picture for its alt text, or a
  note's mark to edit the note. The window fits a phone-sized screen.
- Checking a text document can point out formatting done by hand: a bold or large line that looks
  like a heading and is not one, and whole paragraphs a style should format. Turn on *Hints* in
  Check Document on Linux, or use `:lint hints` in the terminal or `--hints` on the command line.
- `grind serve` works as installed from the Linux packages, which bring the browser page with them.
  The command line's package is about 20 MB, where it was 11.
- With `grind serve`, a document's name can have folders in it: saving as `trip/packing` puts it in
  the folder `trip`, and the page lists documents by folder. *Copy link* in the command palette
  copies an address that opens the document, for anybody who can reach your server.
- Large spreadsheets are faster: saving after changing how a cell looks takes about half the time,
  opening takes less time and memory, and a sum or count over a long range such as `B2:B1048576`
  takes as long as the data in it.

### Fixes

- Saving and editing spreadsheets:
  - Inserting or deleting rows or columns keeps what every other cell holds. Links, part-bold text
    and validation further down could be lost, and functions grind does not have became `#NAME?`. A
    sheet with comments can be saved afterwards, and a large one in seconds rather than minutes.
  - Many saves that were refused go through: after typing over a cell with a comment, picture or
    button, moving or changing a chart in a file from LibreOffice, letting frozen rows go, replacing
    a file's only sheet, taking a checkbox away, or changing a filter or a merge beside a
    conditional format.
  - Renaming a sheet keeps its filter, conditional formats, frozen rows and print ranges, which
    could be lost, and its charts follow when its name has an apostrophe or a dot.
  - A conditional format keeps the range it was given, blank cells and whole columns included. It
    was cut to the filled cells, or lost, on saving.
  - Two merges of the same size side by side are both saved; one was lost. Editing a cell beside
    merged cells keeps how the rest of the row looks.
  - Hiding or showing a row keeps its page break and the rest of its style.
  - A filter that keeps no value is refused. It hid every row.
  - Undoing a change to a name keeps its capitals.
- Formulas and numbers:
  - `INDEX` with one number counts along a single row, so `=INDEX(B1:M1;MATCH(...))` finds its cell.
    It answered `#REF!`.
  - An argument left empty at the end is zero, as in LibreOffice and Excel: `=VLOOKUP(x;A1:B9;2;)`
    and `=MATCH(x;A1:A9;)` look for an exact match. They searched as if the list was sorted.
  - A number is rounded for display as it reads: 1.005 with two decimals shows 1.01, where it showed
    1.00.
  - Editing a time of more than a day and pressing Enter keeps it; it lost a day. A time below zero,
    `-1:30`, is read as one.
  - Typing something that makes another cell an error, such as 0 into a divisor, recalculates the
    sheet and shows the error. Nothing was recalculated.
  - A number in a formula keeps every digit it was written with. It was rounded to fifteen.
  - `SUM(C:C)` and other whole-column references count every cell of an array formula at once, not
    only after saving and opening again.
  - A name may look like a cell past the sheet's edge, such as `RATE2026`. It was refused, or a
    formula using it was 0.
  - The formula bar shows every formula in a form that enters back as the same formula, such as
    `'2024'.A1` and `=A1:INDEX(B1:B9;3)`.
  - Dates run to the year 32767, as in LibreOffice, and a date function that goes past it answers
    `#NUM!` instead of a date that cannot exist.
  - `LOG` with a base of zero, `FACT` of a number just below zero and `DB` for a year past the
    asset's life are errors, `DPRODUCT` of no records is 0, `TEXT` formats a number written as text,
    and `TEXTJOIN` takes a list of delimiters in braces.
  - Number formats follow Excel and LibreOffice more closely: `#,###` leaves a zero blank, `#.##`
    shows `.75`, Excel's `.00` shows 1234.5 as `1234.50`, a "not equal" condition (`[<>0]`) is kept,
    and a negative number in a text cell shows one minus sign.
  - Checking a saved spreadsheet reports a cell address without its brackets (`=S1+B7`) and Excel's
    names for sheets and functions, and `=Sheet2!A1`, when typed, is answered with how to write it.
  - `grind lint`, Trace and *Unused Cells* finish on a spreadsheet whose names are built from one
    another many times over, and a cell says its inputs are incomplete when a name it uses goes
    through `OFFSET` or `INDIRECT`.
  - While typing a formula, an arrow key inside a text no longer puts a cell address into it.
- Charts and columns:
  - A chart shows values below zero: bars hang from the zero line and areas and lines go under it.
    They were left out.
  - A chart made from a table with years across its top (`Region 2024 2025 2026`) takes them as
    names, not as values two thousand high.
  - Fitting a column leaves room for the indent of its cells.
- Editing text documents:
  - Backspace at the front of a table cell does nothing, and deleting a selection that reaches over
    cells empties them and keeps the table. Both joined the cells, and the document could then not
    be saved.
  - Saves that were refused go through: after deleting a whole table, typing in a table whose file
    states equal rows only once, or moving a numbered item out of a list nested in bullets.
  - A click in the empty part of a table cell puts the cursor in that cell, not in the next one.
  - Markdown export writes text that looks like markup as text inside a list too, and leaves `-5`
    and `--option` at the start of a paragraph alone. Reading Markdown keeps an empty list item as
    one, and a code block that is never closed keeps each line once.
  - A table brought in as Markdown no longer takes over the look of one deleted before it.
  - An address `grind text outline` prints for a heading below a skipped level (`§1.0.1`) is
    accepted by the other commands.
- Pages, printing and PDF:
  - A table whose heading row or merged cell is taller than a page prints all its text; some went
    missing. A heading row is no longer left alone at the foot of a page.
  - Tables look as in LibreOffice Writer: columns are as wide where the file gives proportions or
    only some widths, and cells that disagree about the border between them show one.
  - A paragraph's least line spacing ("at least" in Word) is kept, so pages break where they do in
    LibreOffice.
  - Borders are closed on both pages when a page break cuts a paragraph, a double border has the
    widths the document states, and joined paragraphs have no gap in their background.
  - A picture used as a list's bullet stands where the document puts it, a list item's second
    paragraph lines up with the first, and a picture in a header's table stands in its cell.
  - The dots before a tab, as in a table of contents, fill the whole gap, and the number of pages in
    a header is written like the page number beside it: `iii of vi`.
  - Line breaks and repeated spaces in a hand-written `.fodt` show as one space, and the words under
    a reading aid (furigana) are shown.
  - WebP pictures show on the pages on screen, pictures at their own size are sharp there, and
    Windows pictures (EMF and WMF) keep their colours and lines in more cases. In a PDF, an accent
    placed over a letter (x́) sits on it.
- The scratch calculator, `.grind` files and licences:
  - Two numbers on a tape with only a currency sign between them, such as `3$5`, are refused. They
    were read as 35 dollars.
  - A span between two named lines works whatever they are called: `SUM(price:tax)` was refused as
    cells. Deleting the only line a span covers makes it an error; it read two other lines instead.
  - A tape with a line whose currencies cancel out (`price * 9 usd`) opens again after it is saved.
  - A document with a control character or an unusual line separator in it saves as a `.grind` file
    that opens again, and one whose null date is on no calendar is refused with its line.
  - The list of licences names what is in the program. Some seventy libraries it never contained are
    gone.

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
