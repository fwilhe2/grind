**grind User Guide**

This guide explains how to use grind’s spreadsheet and text document programs. Some features vary by platform; the relevant sections identify those differences.

This guide describes grind 0.12.4-dev.

# **1. About this guide**

## **1.1 Who this guide is for**

This guide covers everyday tasks in spreadsheets and text documents, followed by instructions for the terminal, browser, command line and scripts. The command-line and scripting sections are optional.

grind carries this guide with it. To open it, choose User Guide in the main menu or press F1; on Windows it is under Help, and on a Mac it is Help ▸ Grind Help (⌘?). In the terminal, type `:guide`; in the browser, choose User guide in the command palette. The guide opens read-only. To save a copy, run `grind user-guide guide.fodt`.

## **1.2 What grind is**

grind is an office suite with two kinds of document: **spreadsheets** and **text documents**. Both use the OpenDocument Format (ODF), which LibreOffice and other office programs can open and edit. The same files work in other ODF-compatible office programs.

The programs share document formats and core editing features. A document saved in one program can be opened in another.

| Program | What it is | Runs on |
| --- | --- | --- |
| grind-sheet-gtk | The spreadsheet window | Linux (GNOME) |
| grind-text-gtk | The word processor window | Linux (GNOME) |
| grind-tui | Both kinds of document, in a terminal | Linux, macOS, Windows |
| grind web | Both kinds of document, in a browser tab | Any current browser |
| grind for Windows | Both kinds of document, in one window | Windows |
| grind for Mac | Both kinds of document, in one window | macOS |
| grind | Command-line document editor | Linux, macOS, Windows |

Choose the program that fits your platform and workflow. Most screenshots show the Linux desktop programs and the browser.

## **1.3 Key features**

**You can see what is data and what is a calculation.** A spreadsheet can mark every cell as an input, a formula or a label, and show the whole document as readable text. Section 3.12 explains how.

**Formulas can be read in plain English.** `=SUM(B2:B7)` can be shown as *Sum(Number: B2:B7)*, and a long formula can be explained step by step.

**Use the command line to inspect and edit documents.** Scripts can repeat common tasks.

**Generate documents from data with scripts.** For example, a script can create a letter for each person in a list.

## **1.4 Conventions used in this guide**

Keys are written like **Ctrl+S**. A **bold** word is something you see on the screen, such as a button or a menu entry. Text in `this typeface` is something you type. A line that begins with `$` is typed in a terminal, without the `$`.

The keyboard shortcuts are those of the Linux windows. The Windows and Mac programs follow the conventions of their own platform. On a Mac, the **Command** key takes the place of **Ctrl**.

A paragraph that starts with **Tip** shows a quicker way to do something, and one that starts with **Note** points out something easy to miss. Figures are numbered, and the text refers to them by number. Every entry in the table of contents is a link to its section, in the window and in the PDF, and the PDF's bookmarks list the same sections.

# **2. Getting started**

## **2.1 Installing grind**

Every release is on the project's GitHub page, under **Releases**, for 64-bit Intel and Arm computers.

| System | How to install |
| --- | --- |
| Debian, Ubuntu | The `.deb` packages; `grind` installs everything |
| Fedora, RHEL, openSUSE | The `.rpm` packages, the same way |
| Windows | `grind-X.Y.Z-x86_64.msi`, for you alone and without an administrator. The next release's installer updates it in place. |
| macOS | `Grind-X.Y.Z.dmg`, or `brew install --cask fwilhe2/grind/grind-app` |
| macOS and Linux, the command line only | `brew install fwilhe2/grind/grind`, and `brew upgrade` keeps it current |

The first time the Mac program starts, macOS asks you to allow it: open **System Settings ▸ Privacy & Security** and choose **Open Anyway**. On Linux, an Ansible role installs and upgrades the desktop programs and the `grind` command on many computers at once.

Instead of the .deb or .rpm packages, the spreadsheet and the word processor also come as two Flatpaks with every release, for any Linux desktop with Flatpak, and the way to install them on Fedora Silverblue and the other atomic desktops. They install for you alone, with no administrator, and run in Flatpak's sandbox. This command installs both and checks once a day for a new release:

```
$ curl -fsSL https://raw.githubusercontent.com/fwilhe2/grind/main/scripts/flatpak-update.sh | bash -s -- --timer
```

Run it without `--timer` to install or upgrade just once, and with `--remove` to take both away again. Your documents and settings stay where they are.

## **2.2 Starting a program**

Start a program from your desktop's application menu, or from a terminal with the name of a file. Without a file name you start with an empty document.

```
$ grind-sheet-gtk budget.fods
$ grind-text-gtk letter.fodt
$ grind-tui report.fodt
```

The terminal program, `grind-tui`, identifies a spreadsheet or text document from its contents. To start a new text document, run `grind-tui --text`.

The Windows and Mac programs, the terminal and the browser open to a welcome screen. Choose a new spreadsheet, a new text document, an existing document, or one to start from: a monthly budget, a list of shared expenses that works out who owes whom, a letter, or meeting notes. In the Linux windows the menu's New from Starter has the ones of its kind.

## **2.3 The spreadsheet window**

![The spreadsheet window with a household budget](user-guide.images/img-8e132112a252f5ae.png)*Figure 1: The spreadsheet window, with a household budget*

The window has four parts (Figure 1):

- **The header bar** at the top, with the document name, undo and redo, and buttons for opening and saving files, searching, viewing options and the main menu.
- **The format bar** below it, which changes how the selected cells look.
- **The formula bar**, which shows the address of the selected cell on the left and its content on the right.
- **The grid**, with the sheet tabs below it.

## **2.4 The word processor window**

![The word processor window with a short report](user-guide.images/img-23f90383975d7e2b.png)*Figure 2: The word processor window, with a short report*

The word processor (Figure 2) has a header bar like the spreadsheet's, a toolbar for block styles and character formatting, and the page you write on. The status bar at the bottom shows the kind of the current block, the number of words, the reading time and the spelling language. In the picture, the misspelt word *anual* has a red wavy line.

## **2.5 Opening documents**

Press **Ctrl+O** to open a document. grind opens:

- OpenDocument spreadsheets and text documents (`.ods`, `.fods`, `.odt`, `.fodt`),
- the plain-text `.grind` form (section 9.4),
- Excel workbooks (`.xlsx`) and Word documents (`.docx`),
- CSV and TSV files, as spreadsheets,
- Markdown files (`.md`), as text documents that save back as Markdown (section 4.7).

grind decides what a file is by reading it, not by its name. An Excel workbook, a Word document or a CSV file is converted into a **new, unsaved document**. The original file is never changed. When everything came across, nothing is said; when something could not be carried over, a message names it and stays until you close it, and Import Report in the menu lists everything the conversion carried and left behind. grind reads these formats but does not write Excel or Word files.

**Recent documents.** The windows' open dialog lists the documents you used last under **Recent**; on Windows they are also added to the system's recent documents. The terminal's welcome pane lists the last nine, and the keys `1` to `9` open them. The browser keeps a copy of the last four documents you opened or saved, because a web page cannot reopen a file from your disk; they are on its welcome pane and in the command palette, and **Forget the recent documents** removes them.

**A large file.** While one opens, the Windows program, the browser and the Mac app show a dialog with Cancel, and the terminal says so in its status line, where Esc stops it. Cancelled, the document you had stays as it was. In the browser, a long text document then says "Setting the pages…" until its pages are there.

**Dropping a file.** Drop a document on a window to open it, as Open would: on a Mac it opens in a window of its own. Drop a picture on a text document to put it in below the paragraph you are in. A file grind does not open is refused with a message saying why. The terminal has no window to drop on.

## **2.6 Saving documents**

Press **Ctrl+S** to save. A document without a name asks for one. In the word processor, **Ctrl+Shift+S** saves under a new name.

grind writes ODF in two forms:

- **A flat file** (`.fods` or `.fodt`) is a single readable text file. This format is useful for version control.
- A **package** (`.ods`, `.odt`) is a compressed archive, which is what most other programs save by default.

Both open in every program that reads ODF. Choose the form by the extension you give the file. For a new document, Save As suggests its title as the name, or else what it begins with. A name with neither extension, and the name **Save As** proposes, takes the form the setting `document-form` chooses: flat, unless you change it in **Preferences** (section 8.8).

**Note:** When you save a document created in another program, grind preserves content and formatting it does not support. If grind cannot preserve that content, it refuses to save the document.

## **2.7 Undo and redo**

**Ctrl+Z** undoes the last change and **Ctrl+Shift+Z** redoes it. In the word processor, **Ctrl+Y** also redoes. A change that touches many cells at once, such as a fill or a replace, is undone in one step. After an undo or a redo, the cells or paragraphs it changed light up for a moment, so you can see what came back, and a spreadsheet scrolls to them when they are out of sight. The terminal marks them until the next key. Undo and Redo say what they would take back or bring back: the menu item, or the button's tooltip, reads Undo Typing in B4 or Redo Insert rows 4–6, and the terminal says what it undid. With --session, grind sheet undo and grind info say it on the command line too. Deleting rows or columns, sorting, fitting and Normalize Number Locale say what they did in a passing message that carries Undo; on Windows and in the terminal the message says which key takes it back.

## **2.8 Metadata and anonymous saving**

A document can say what it is and who wrote it: a title, a subject, a description, keywords and an author. grind writes these only when you ask, so saving a document leaves them as they were. Every window shows them under Document Properties, in its menu (:properties in the terminal, the command palette in the browser), where you can change the title, subject, description, keywords and author; the next save writes them, and Undo takes a change back. In the terminal, :meta title Quarterly report sets one. In a terminal, grind meta prints them and sets them one field at a time. Given --author with no name, it writes yours: the setting identity.name (section 8.8), or else your account's full name.

```
$ grind meta report.odt --title "Annual report" --keyword finance --author
```

A PDF exported from the document carries the same title, author, subject, keywords and creation date. Each export asks how much of that it says: every property, anonymous (no author and a fixed date), or none at all (:pdf --anonymous or :pdf --without-properties in the terminal).

**Anonymous saving.** To give a document away without your name in it, save it anonymously. grind then writes no name, no time and no printer, and takes out the ones the file already carries: who made, saved and printed it and when, how long it was edited, the template's path, the authors and dates of comments and tracked changes, and the printer it was last printed on. The text and its formatting are untouched, and a PDF exported anonymously has no author and a fixed date.

--anonymous does this for one command, and grind --anonymous meta letter.odt does it to a file without changing anything else. The setting identity.anonymous does it for every save and every export, in every window, until you turn it off. The browser version cannot read this setting; grind serve applies it to what the page saves.

```
$ grind settings set identity.anonymous on
```

## **2.9 The windows on each platform**

grind's programs can do the same things on Linux, Windows and a Mac, but each is laid out the way programs on its own system are. The figures in this guide show the Linux windows.

On Linux the header bar at the top has a few buttons and the main menu, and the format bar under it formats the selection. In the word processor, the + button inserts a picture, a table, a link or a note at the cursor, and the View button holds the zoom, the outline, the Details pane, Focus Mode, Show Bookmarks and Show Source (Figure 3). Find a Command has everything else, the commands you ran last first: press Ctrl+Shift+P, or Ctrl+K in the spreadsheet, or click the magnifying glass. The Details button at the right of the header bar, or Alt+Enter, opens a pane at the right that says what is selected; Details is also in Find a Command and in the word processor's View menu. The pane starts closed. In a narrow window the format bar moves to the bottom, where a thumb reaches it, and scrolls sideways when it does not fit; the pane, and the word processor's outline, lie over the document, and the word processor's View menu moves into its main menu.

![The word processor's header bar, with the View menu open](user-guide.images/img-4390a39c5d87862d.png)*Figure 3: The word processor's header bar, with the View menu open*

**On Windows** the menu bar has every command: File, Edit, View, Insert, Format, Sheet, Data, Tools and Help, with Sheet and Data for spreadsheets only. Under it is a **command bar**, as in File Explorer: save, undo, cut, copy, paste, bold, italic and underline, then the number format, or in a text document the font and the size. After those come buttons for what is selected:

| Selected | Buttons |
| --- | --- |
| A range of cells | Sort A–Z, Sort Z–A, Filter, Chart, Merge |
| Whole columns or rows | Insert, Delete, Hide, Width… or Height… |
| A chart | The other kinds of chart, Edit, Delete |
| The insertion point in text | Table, Picture, Bookmark…; on a link, Link… and Remove Link first |
| A picture | Describe… |

Over selected text it offers Link…, which is also Insert ▸ Link… (Ctrl+K). The rest of the formatting is behind **…** at the end of the bar, and in the Format menu. When the window is too narrow for every button, the last ones move behind **…** too. The **Details pane** at the right says what is selected. Open and close it with **View ▸ Details Pane**, **Alt+Shift+P** or the button at the right-hand end of the command bar. It starts closed, as File Explorer's does.

**On a Mac** the menu bar has every command, and **Help** finds any of them by name. The **toolbar** has the sidebar button, **Insert**, **Sort**, **Filter** and **Zoom** (**Insert** and **Zoom** in a text document), and at its right-hand end the **inspector** button. To put other buttons on it, the formatting among them, choose **View ▸ Customize Toolbar…** or Control-click the toolbar; the Mac remembers your choice. The **inspector** at the right holds the formatting and is open at first. At its top it says what is selected. For cells it has three tabs: **Text** (bold, italic, underline, strikethrough, alignment, indent, wrapping and colour), **Number** (the format, decimals and thousands) and **Cell** (the background colour, and clearing the formatting). For text it has the paragraph's kind, the emphases and the colours. Open and close it with **View ▸ Show Inspector** (**Option+Cmd+I**) or the toolbar's button; **View ▸ Show Source** opens in its place. **Format ▸ Font ▸ Show Fonts** (**Cmd+T**) and **Show Colors** (**Shift+Cmd+C**) open the panels every Mac program shares.

**What the pane says** is the same everywhere. For cells: their size, how many are filled, the sum and average of their numbers, how many formulas they hold, whether they are merged, and which formatting is on, off or on some cells only; for a chart, its kind. For text: the kind of paragraph, how many words and characters are selected, the table cell or link it is in, a picture's description, and which emphases are on, off or on some of the text only.

Each window remembers, for every document, the size it last had, whether it filled the screen, whether the Details pane was open, and the zoom, and opens that document the same way next time. It keeps these on your computer, never in the document.

# **3. Working with spreadsheets**

## **3.1 Cells and addresses**

The grid is made of numbered rows and lettered columns. The place where a row and a column meet is a **cell**, named by its column and row: the cell in column B, row 3 is **B3**. A rectangle of cells is a **range**, named by two corners: **B2:B7**. A cell on another sheet carries the sheet's name: **Prices.B2**.

## **3.2 Moving around and selecting**

| Keys | What they do |
| --- | --- |
| Arrow keys | Move one cell |
| Ctrl+arrow | Jump to the edge of the data |
| Home, End | Go to the start or end of the row |
| Ctrl+Home, Ctrl+End | Go to the start or end of the sheet |
| Page Up, Page Down | Move a screenful |
| Shift with any of these | Extend the selection |
| Ctrl+A | Select the block of filled cells around the cursor; each press takes in the nearest block, then all the data, then the whole sheet |

You can also click a cell, drag across a range, or click a row number or a column letter to select the whole row or column. To go to a cell, type its address, or the name of a named range, in the name box at the left of the formula bar.

With more than one cell selected, the status bar adds them up: their sum, how many are filled, and their average. Click it to copy the sum; right-click it (Control-click on a Mac) to insert the sum, count or average of each column in the row under the selection. In the terminal, :total copies the sum and :sum-below, :count-below and :average-below insert them.

## **3.3 Entering data**

Select a cell and type. **Enter** accepts the entry and moves down. **Tab** accepts it and moves right. **Shift** with either moves the other way. **Esc** cancels. Enter and Tab also move on from a cell you are not typing in. On Linux and in the browser, Enter after several Tabs starts the next row in the column you began in. To change what is already in a cell, press **F2** or double-click it.

grind decides what you typed by these rules:

- A leading `=` makes a formula.
- A number makes a number, read with the document's locale (section 3.10). `50%` makes a percentage, which calculates as 0.5 and shows as typed.
- A date written year first, `2026-01-31`, makes a date; a clock time, `12:30`, makes a time, and one past a day, `37:30`, a length of time.
- Other ways of writing a date work too, and always show as `2026-12-30`: `30.12.2026` with the day first, `12/30/2026` and `30/12/2026`, whichever day there is, and `2026/12/30`. When `1/5/2026` could be two days, the document's language decides and a message names the other day. In a paste, the other dates of the column decide.
- A date with a two-digit year, `30.12.26`, stays text, and so does a whole number too long to keep all its digits, `12345678901234567890`. In every window a button beside the message makes it a date or a number.
- **Ctrl+;** enters today's date, which stays that date, while `=TODAY()` changes every day. In a cell you are editing, it goes in at the cursor. The menus call it **Insert Today's Date**. On a Mac it is **Control+;**.
- **Pick a Date…** opens a calendar under the cell: click a day, or move with the arrow keys and press Enter. **Alt+↓** (**Option+↓** on a Mac) opens it on a cell that holds a date.
- A duration, `2 days`, `90 min`, `1 week` or `2 days 4 hours`, makes a number of days and shows as `7 days`, so a column of durations adds up. Months and years stay text.
- `TRUE` and `FALSE` make logical values.
- Anything else is text.

**Tip:** To enter text that looks like a number, a date or a formula, such as the part number `007`, start it with an apostrophe: `'007`. A date without a year, such as `31/1` or `MARCH1`, stays text, so a gene symbol or a product code is never changed into a date behind your back. Editing a percentage starts from `50%`, not from `0.5`.

## **3.4 Formulas**

A formula starts with `=`. It can use numbers, cell references, ranges, the operators `+ - * / ^`, the comparison operators `= <> < > <= >=`, and functions:

```
=B2*1.19
=SUM(B2:B7)
=IF(C2>B2; "over budget"; "ok")
=VLOOKUP(A2; Prices.A2:B40; 2; FALSE())
```

Arguments are separated by a semicolon. When you press **Enter**, the cell shows the result and the formula bar keeps the formula.

**Help while typing.** When you start a function name, grind lists the functions that fit. Press **Tab** to accept one. A hint below the formula bar shows the function's arguments and which one you are typing. **Enter** always finishes the cell, even while the list is shown.

**Pointing at cells.** While you edit a formula, you can click a cell or use the arrow keys to put its address into the formula.

**Fixing a reference with F4.** A reference such as `B2` moves when the formula is filled or copied. Put the cursor in it and press **F4** to fix it with `$` markers: `$B$2` stays put, `B$2` keeps its row, `$B2` its column, and a fourth press brings back `B2`. This works in every spreadsheet window and in the terminal.

**Recalculation.** A formula recalculates when a cell it depends on changes. Press **F9** to recalculate the whole document. A recalculation that takes long does not stop you: in the terminal, in the browser, on Windows and on the Mac, what you type meanwhile is done afterwards, in order.

**Rounding errors.** A computer stores 0.1, 0.2 and 0.3 not quite exactly. grind allows for that, as LibreOffice does: `=0.1+0.2=0.3` is TRUE and `=0.1+0.2-0.3` is 0. Numbers that differ by more than such an error are different, and whole numbers of up to 15 digits are always compared exactly. The page `doc/arithmetic.md` in grind’s source code says how exact each group of functions is.

**A range across sheets.** `=SUM(Jan.B2:Mar.B2)` adds up B2 on every sheet from *Jan* to *Mar*, including any sheet between them. Totals, counts, averages, minimum and maximum work across sheets this way; lookups and conditional sums such as `COUNTIF` do not, and show `#VALUE!`. Workbooks from Excel that write `Jan:Mar!B2` now calculate too. Deleting Jan or Mar narrows the range to the sheets that are left.

**Several ranges at once.** `=SUM(A1:A3~C1:C3)` adds up both ranges, and a cell they share counts twice. Totals, counts and `COUNTIF` read every range in the list; `AREAS` says how many there are, and `INDEX` picks one by its number. Workbooks from Excel that write `(A1:A3,C1:C3)` calculate too.

**Array formulas.** A document from LibreOffice or Excel can hold array formulas, whose one formula fills several cells (shown in braces there, and entered with Ctrl+Shift+Enter). grind calculates them, and they stay array formulas when it saves. The cells of an array formula change together: to change one, clear all of them first. Cells cannot be merged over the first cell of an array formula. grind does not create new array formulas.

**Constants in braces.** A formula can hold a small table of its own: {1;2;3} is three values in a row, and | starts the next row, so {1;"low"|10;"high"} is two rows of two. =SUM(COUNTIF(A1:A9;{"red";"blue"})) counts the cells that hold either colour, because COUNTIF is worked out once for each value in the braces, and =VLOOKUP(B1;{1;"low"|10;"high"};2) looks B1 up in the table written into the formula. Only numbers, text, TRUE and FALSE can stand in the braces. Excel writes the same table as {1,"low";10,"high"}, and its workbooks import as such.

**Functions that return a table.** MMULT, TRANSPOSE, MINVERSE, MUNIT and FREQUENCY work out a whole table of values. Inside another function the whole table is used: =INDEX(FREQUENCY(B2:B30;{50;100});2) counts the values above 50 and up to 100, and =SUM(MMULT(A1:B2;C1:C2)) adds up a matrix product. In an array formula from LibreOffice or Excel, each cell shows its part of the table; in an ordinary cell you see its first value.

## **3.5 Functions**

grind implements the functions of the OpenFormula standard's core set, plus many common ones beyond it: 255 functions in all, among them `SUM`, `AVERAGE`, `COUNTIF`, `SUMIF`, `IF`, `VLOOKUP`, `XLOOKUP`, `ROUND`, `DATE`, `TODAY`, `PMT`, `TEXT` functions such as `LEFT` and `CONCATENATE`, and many more. Workbooks from Excel that use its newer names, such as `MAXIFS`, `STDEV.S` or `NORM.DIST`, recalculate too.

To browse them, choose **Functions…** from the main menu or the command palette. The list gives each function a plain-English name, a category and a short description. In a terminal, `grind sheet functions` prints the same list.

If a document uses an unsupported function, grind keeps the saved result in the cell and reports which cells are affected.

## **3.6 Reading a formula in plain English**

The formula bar can show a formula as a sentence. `=ROUND(A1; 2)` reads as *Round(Value: A1, Digits: 2)*, and `=SUM(B2:B7)` as *Sum(Number: B2:B7)*. This only changes how the formula is shown, never the formula itself. Turn it on and off with **Read Formulas as Sentences** in the View menu.

Choose **Explain This Formula** to see each part of a nested formula and the value it produces.

## **3.7 Filling, copying and clearing**

To repeat a formula down a column, select the cell with the formula and the cells below it and press **Ctrl+D**. **Ctrl+R** fills to the right. References in the formula move along: `=B2*2` filled down becomes `=B3*2`. Ctrl+D and Ctrl+R always copy.

**Continuing a series.** In every spreadsheet window, drag the small square at the corner of the selection, the **fill handle**, and grind continues what the selection starts. `1`, `2` goes on as `3`, `4`, `5`; one date steps by a day; dates a month apart go on by months, and month ends stay on month ends. Anything else, such as text or a formula, is repeated, a formula's references moving along. New cells take the format of the cells they continue, and the whole drag is one undo step. **Double-click** the fill handle to fill down as far as the column beside it goes. On the command line, `grind sheet extend book.ods A1:A2 A12` does the same.

Ctrl+C, Ctrl+X and Ctrl+V copy, cut and paste. A copied range is placed on the clipboard as tab-separated text, so it pastes into any other spreadsheet or a text editor, and as a table of what the cells show, so it pastes into a word processor as a table. A table copied from a web page or a word processor pastes as cells. Delete clears the selected cells.

**Paste Special.** In the Linux spreadsheet window, the cell menu's **Paste Special** submenu pastes in other ways:

| Entry | What it does |
| --- | --- |
| Paste Transposed | Rows on the clipboard land as columns |
| Paste Adding, Paste Subtracting | Adds the copied numbers to the cells under them, or subtracts them |
| Paste Multiplying, Paste Dividing | Multiplies or divides the cells under them by the copied numbers |

To raise every price by five per cent, copy a cell holding `1.05`, select the prices and choose **Paste Multiplying**. A number becomes the result, and a formula is wrapped as `=(…)*1.05`; text and empty cells are left alone. It is one undo step. On the command line it is `grind sheet paste book.ods B2:B20 1.05 --op multiply`, and `--transpose` turns rows into columns.

## **3.8 Formatting cells**

The format bar acts on the selected cells. From left to right it has the brush; bold, italic, underline and strikethrough; left, centre and right alignment; less and more indent; text wrapping; borders; text colour and fill colour; the number format; and **Clear**, which removes the formatting. To give cells the look of others, select the others, click the brush at the very left, then select the cells that should look the same. The cell menu has the same as **Copy Formatting** and **Paste Formatting**; the value in each cell stays as it is.

In a dark theme, light cell fills are toned down on screen so the sheet is easier to read; the saved colour stays as you chose it.

On Windows the command bar holds the formatting, and on a Mac the inspector does; section 2.9 shows where each is, and the pane that says what is selected.

The number format decides how a number is shown. Choose from the list:

| Format | Shows 1234.5 as |
| --- | --- |
| General | 1234.5 |
| Number | 1,234.50 |
| Percent | 123450.00% |
| Currency | 1,234.50 € |
| Date, Time, Date and time | the number as a date or a time |
| Boolean | TRUE or FALSE |
| Text | the value as it was typed |

The euro, the dollar and the pound come first; the other currencies are in a longer list, by name. In the terminal, `:format currency chf` takes any currency code. For a symbol of your own, use `grind sheet format --symbo`l. Two more are for lengths of time and for measures. **Duration** shows how long something took, counting past a day: a day and a half is `36:00:00`, where Time would show the clock reading `12:00:00`. **Fraction** shows a number as a whole and a fraction, `3.75` as `3 3/4`, in up to two digits. In a cell formatted that way you can type `3 1/2`; in any other cell, `1/2` stays text.

**Note:** The separators depend on the document's locale (section 3.10). Formatting never changes the value itself: a cell showing 1,235 may hold 1234.5, and calculations use 1234.5.

**Column widths and row heights.** Drag the line between two column letters to change a column's width. Double-click it to fit the column to what it holds: every number, and the text the next cell would cut. A title or a note that can run on into empty cells does not widen it, and one far longer than the rest of its column is cut. Rows work the same way, and grow by themselves to fit wrapped text. **Fit Content to Cells** fits every column at once, and gives back the height of each row whose wrapped text no longer suits it. Turn on **Fit on Open** in the View menu and every spreadsheet opens fitted, on screen only: the file keeps its own sizes until you choose **Keep These Sizes**, and resizing a column by hand shows that sheet's own sizes again.

**Zoom.** Hold **Ctrl** and turn the mouse wheel, or press **Ctrl++**, **Ctrl+-** and **Ctrl+0**.

## **3.9 Sheets**

A document can have several sheets, shown as tabs at the bottom of the window. Click **+** to add a sheet. Right-click a tab to rename or delete it. When you rename a sheet, grind updates every formula, name and chart that refers to it, and one **Ctrl+Z** undoes the whole rename. Drag a tab onto another to move its sheet there; on a Mac, drag the sheet in the sidebar. Formulas still name the same sheets. To hide a sheet, right-click its tab and choose Hide; Show Hidden Sheet… brings one back. A hidden sheet has no tab, formulas still use its cells, and the last sheet shown cannot be hidden. A document opens on its first sheet that is not hidden. Freeze Rows and Columns, in the View menu, keeps the rows above the selected cell and the columns left of it in place while the rest of the sheet scrolls; choose it again to unfreeze. Rows and columns frozen in another program are kept. When you scroll past a first row that looks like column headings, grind offers once to freeze it in place. As you type text in a cell, grind offers a matching entry already in that column; press **Tab** to complete it. When a selected cell shows an error such as #VALUE! because a cell it uses holds text, the status bar names that cell, for example B4 is text: "n/a"; click it to go there (in the terminal, :cause).

## **3.10 The document's locale**

Every spreadsheet can state a **locale**, which decides how numbers are written and read. In a German document you type `1.234,50`; in an English one, `1,234.50`. Because the locale is stored in the document, everybody who opens it sees the same numbers. Set it in **Document Settings…** in the main menu, which also shows a sample of how a number will look. A new spreadsheet starts in your own locale: the setting `locale` (section 8.8), or else your system's. A document that already states a locale keeps it. A spreadsheet put together from other files can end up spelling numbers two ways, or holding numbers as text that calculations skip. `grind lint` finds both, and `grind sheet normalize-locale` (or **Normalize Number Locale** in the main menu) puts them right in one undo step, leaving a number such as `1.234`, which could mean a thousand times more or less, for you to decide.

## **3.11 Charts**

To draw a chart, select the table, including its headings, and choose **Insert a Chart** from the command palette or the cell's context menu. The chart dialog shows a live preview. grind guesses which row or column holds the labels and whether the data runs down or across, and you can change the guess. Bar, line, pie and area charts are available.

A chart sits on the sheet. Click it to select it, drag it to move it, and drag one of its eight handles to resize it. **Shift** on a corner handle keeps the proportions. **Delete** removes the selected chart, the arrow keys nudge it, and **Esc** lets go.

To change a chart after it is made, right-click it and choose **Edit Chart…**. The dialog changes the kind (bar, line, pie or area), the title, the legend, the cells it reads from, and the axes' titles, labels and gridlines, with a preview as you go. The vertical axis can start and end where you say, so a figure moving between 92 and 98 is not a flat line at the top, and it can be logarithmic, for figures from tens to millions. Colours of a series or of a single bar or slice are set with `grind sheet chart-style`. In the browser the palette offers **Change the chart…**, and the Windows and Mac programs have a Chart menu that does the same in words, such as y-min=90 y-max=auto y-log. To use a chart in a slide or a web page, choose Export Chart… from the same right-click menu and save it as a PNG picture or an SVG drawing; in the browser the palette's Save the chart as a PNG picture downloads one.

**Which way a chart runs.** A table that lists its dates newest first, like a bank statement, is charted oldest to newest from left to right without being asked. To turn any chart round, tick **Reverse Order** in the chart dialog, or add the word `reversed` in **Change the chart…**.

## **3.12 Seeing what a spreadsheet is made of**

Use cell roles to distinguish entered values, formulas, labels and errors in a spreadsheet.

![Cell roles: inputs in blue, calculations and labels marked](user-guide.images/img-54615a9951d59dd9.png)*Figure 4: Cell roles — inputs in blue, calculations and labels marked*

Turn on **Show What Each Cell Is** in the View menu. Every cell gets a small mark (Figure 4):

| Mark | Meaning |
| --- | --- |
| Filled diamond, blue | An input with a name, used by formulas |
| Hollow diamond | An input, such as a number in a table |
| ! | A number that a formula uses by its address, without a name. Consider naming it |
| = | A calculation on the same sheet |
| Arrow | A calculation that reads another sheet |
| T | A label |
| Cross | A formula that gives an error |
| \~ | A formula whose saved value is out of date |

**Show Where Names Live** outlines every named range. **Show Formulas** shows formulas instead of their results. **Show the Source** (**Ctrl+Shift+U**) shows the whole document as plain text, one line per cell, and selecting a line selects its cell. None of these views changes the document.

**Trace Dependencies** shows what a cell is made of and what it feeds. Right-click the cell and choose **Trace Dependencies** (on Windows it is in the Data menu, on the Mac in the View menu). A solid line goes round the cells it reads and a dashed one round the cells that read it, thicker one step away than further off (Figure 5). The pane beside the grid lists both, with what each cell shows; choose a line to go there. The list also names the conditional formats and charts that read the cell, says where a cycle closes and which references point at nothing, and warns when OFFSET or INDIRECT may hide cells. Choose **Trace Dependencies** on the same cell again to stop. In the terminal the command is `:dependencies`; in the browser it is **Trace dependencies** in the command palette.

![A cell's dependencies: what it reads outlined solid, what reads it dashed, and both listed beside the grid](user-guide.images/img-896cf62a994fce78.png)*Figure 5: Trace Dependencies on a total*

## **3.13 Finding and replacing**

Press **Ctrl+F** to search. grind searches what the cells show, and moves to each match in turn. The replace field changes text and formulas in every matching cell, as one change that **Ctrl+Z** undoes.

## **3.14 Checking a spreadsheet**

Press **F8** for **Check the Document**. grind lists problems such as a formula that gives an error, a reference to an empty cell, a saved value that is out of date, or a misspelt word. It also finds mistakes inside formulas: a number typed over one cell of a formula filled down a column, a total whose range stops one row short, and a rate typed into a formula when a named cell already holds it. Among numbers, it warns about a number written with its unit as text, such as `500 USD`, `3 kg` or `€12`: a sum over the column would skip it. Click an entry to go to the cell.

Press **Shift+F8** for **Mark Cells with Findings**, in the View menu. Every cell with a finding gets a small triangle in its top-left corner, orange for a warning and red for an error, so a sheet that mixes `1,5` and `2.25` shows each cell that went wrong rather than naming the column once. Point at a marked cell to read what is wrong; in the browser, on Windows and in the terminal, moving to one shows it on the status line too. Nothing in the document changes, and the same key turns the marks off. In the terminal the command is `:findings`; `grind sheet view --findings` prints the same from the command line.

## **3.15 CSV files**

Opening a CSV or TSV file makes a new spreadsheet from it. To read a CSV file into the spreadsheet you have, use **Import CSV**; to write a range out, use **Export CSV**. grind finds the delimiter from the file's content. Fields that look like numbers become numbers, and a field such as `007` stays text.

## **3.16 Merging, hiding and turning cells**

**Merging.** Select a range, right-click it and choose **Merge Cells**: its top-left cell is drawn across the whole range, for a title over a table. What the other cells held is kept out of sight and comes back with **Unmerge Cells**.

**Hiding rows and columns.** Right-click a row number or a column letter and choose **Hide Rows** or **Hide Columns**. With several selected, all of them are hidden. A small marker shows where they are; click it to show them again. Calculations still use hidden cells.

**Row heights.** A row grows by itself to hold wrapped or turned text. **Fit Row Height** in the command palette gives rows back to their content after you changed them by hand.

**Turning text.** The **Text Rotation** button on the format bar turns the text of the selected cells: angled up or down, rotated to read upwards or downwards, or back to **No Rotation**. It is useful for narrow column headings.

## **3.17 Inserting and deleting rows and columns**

With the keyboard, **Alt+Shift+↑** inserts a row above the cell and **Alt+Shift+↓** one below it; **Alt+Shift+←** and **Alt+Shift+→** insert a column to its left and to its right. On a Mac, hold **Option+Cmd** with the arrow instead. As many rows or columns are inserted as are selected, and the new ones are selected afterwards.

With the mouse, point at a row number or a column letter and click the small arrow on it. Its menu has **Insert Rows Above**, **Insert Rows Below** and **Delete Rows**, or **Insert Columns Left**, **Insert Columns Right** and **Delete Columns**. A right click on the number or the letter opens the same menu, and a right click on a cell offers to insert there. In the browser there is an **Insert** button in the second bar as well. Windows and the Mac have no small arrow: right-click, or use the **Insert** menu.

Every formula and name keeps reading the same cells. A total over `B2:B9` grows to `B2:B10` when a row is inserted inside it, and a reference to a deleted cell becomes `#REF!`, so nothing points at the wrong number without saying so. A filter, a merged range and conditional formatting move with their cells. A checkbox moves with its cell, and its link and a chart's ranges follow as a formula does. Rows cannot be inserted or deleted through the middle of an array formula: clear it first.

In the terminal, `o` and `O` insert a row below and above. `:insert-rows`, `:insert-rows-below`, `:insert-cols` and `:insert-cols-right` insert as many as are selected, and `:delete-rows` and `:delete-cols` take them away. On the command line:

```
$ grind sheet insert-rows book.ods A5 --count 2
$ grind sheet delete-cols book.ods C1
```

## **3.18 Names**

A **name** stands for a cell or a range, so a formula can say `=B2*vat` instead of `=B2*$F$1`. Select the cells, right-click and choose **Name This Range…**. **Names…** in the main menu lists every name: renaming one changes every formula that uses it, and a name can be removed by writing its cells back into each formula.

A number typed into a formula is easy to miss when it changes. Put the cursor on it and choose **Extract a Number into a Named Cell…**: grind moves it into a cell of its own, names that cell, and makes the formula use the name. On the command line it is `grind sheet extract book.ods D2 0.19 --to F1 --name vat`.

## **3.19 Checkboxes, comments, links and what may be typed**

A cell can hold a **checkbox** that shows whether another cell is TRUE or FALSE. Click it, or select its cell and press **Space**, to tick or untick it; the linked cell changes with it, so formulas can count what is ticked. Every program draws and ticks checkboxes. To add one, use the command line:

```
$ grind sheet checkbox orders.fods E3 --link F3
```

A **comment** is a note on a cell that is not part of its value. It is kept when you save, imported from Excel workbooks, and moves with its cell when rows are inserted or sorted. A small purple triangle in the top right corner of a cell says that it has one. Select the cell to read the comment in the status bar, or in the terminal on the formula line. In the Linux window and the browser it also shows when you point at the cell.

To add a comment or change it, right-click the cell and choose **Comment on This Cell…** (in the browser it is also under **Ctrl+K**). Emptying the text takes the comment away. In the terminal, type `:comment` and the text, and `:comment!` to remove it.

On the command line you can also sign a comment. A name or a date is written only when you give one:

```
$ grind sheet comment orders.fods C5 "Check with Ana" --author Ben --date 2026-08-20T09:30:00
$ grind sheet comment orders.fods
```

The second command lists every comment. Give a cell alone to read its comment, and add `--remove` to take it away.

The text of a cell can be a **link** to a web page, a mail address or another place in the spreadsheet. It is blue and underlined, and the status bar shows where it goes when you select the cell. Hold **Ctrl** and click it to follow it (⌘ on a Mac), or choose **Open Link** from its context menu. grind opens web and mail addresses in your browser and mail program, and no others. In the terminal, `:follow` goes to a place in the spreadsheet and shows any other address.

To add a link or change it, choose **Link This Cell…** from the context menu. Type an address such as `https://example.org/`, or `#Orders.A1` for a cell of the same spreadsheet. Emptying it makes the cell plain text again. An empty cell shows the address. Only text can be a link, not a number or a formula. Links are kept when you save, sort and insert rows, and imported from Excel workbooks.

On the command line, `grind sheet link orders.fods B5 https://example.org/ --text "Our shop"` links a cell and says what it shows. Without a cell, the command lists every link, and `--remove` makes a cell plain text again.

A cell can say **what may be typed into it**: an entry from a list, a whole number from 1 to 5, a date in this year. Anything else is refused with a message, or only remarked on when the spreadsheet says so. Such rules are kept when you save, follow their cells when rows are inserted, and are imported from Excel workbooks. Only typing is checked: what a cell already holds stays, a paste goes in as it is, and you can always empty a cell.

A cell with a list has a small button beside it when you select it. Press the button, or **Alt+↓** (**Option+↓** on a Mac), and choose an entry. If the rule has a help text, the status bar shows it. An entry that is refused stays open so that you can correct it; **Esc** gives it up. In the terminal, `:choose` opens the list.

To set a rule, select the cells and choose **Accepted Entries…** from the context menu, or type `:accept` and the rule in the terminal:

- `open, sent, paid` offers these entries.
- `=D2:D9` offers what is in those cells.
- `1..5` or `>=0` accepts a number within bounds, and `whole 1..5` only a whole one.
- `>=2026-01-01` accepts a date, and `length <=10` a short text.

Empty the field to accept anything again.

On the command line, a rule can also have messages of its own:

```
$ grind sheet validate orders.fods D2:D50 --list open sent paid
$ grind sheet validate orders.fods E2:E50 --whole 1..5 --error "One to five"
$ grind sheet validate orders.fods F2:F50 --date ">=2026-01-01" --warn
$ grind sheet validate orders.fods
```

The last command lists every rule. A list can also come from cells, with `--from H1:H9`, and `--formula` takes a condition of your own. `--warn` lets anything in and only says so, and `--clear` takes the rules of a range away.

## **3.20 Filters and tables**

**Filtering rows.** Select a table, including its headings, and choose **Filter Rows** from its context menu. Each heading gets a small button; click one and choose which values to show. In a column whose cells take their entries from a list (section 3.19), the values are in the order of that list. In a long list, type part of a value: the values that contain it are listed and ticked, and Enter shows their rows. Capital letters and accents make no difference. To keep the values you chose before as well, tick Add to what is shown. In a column of numbers, amounts or dates you can type a condition instead: > 5000 keeps what is more than 5000, > 1000 < 5000 what lies between, <> 0 all but zero, and > 2026-01-01 what comes after that day. A new row that fits the condition shows by itself. To take a condition away, empty the field and press Enter, or choose Clear. Rows that do not match are hidden, not deleted, and formulas still use them. What you do to a selection, such as copying, deleting, filling or formatting it, leaves the hidden rows out, and so does the sum in the status bar. What you paste goes into the rows that show, one after the other. Choose **Filter Rows** again to remove the filter.

**Sorting rows.** Put the cursor in the column to sort by and choose **Sort Ascending** or **Sort Descending** from the context menu or **Find a Command** (the palette in the browser, the Data menu on Windows, the Edit menu on a Mac, `:sort` and `:sort desc` in the terminal). With one cell selected, the whole table around it is sorted; with a range selected, only that range. A first row of headings above rows of numbers stays where it is. Numbers come before text, and empty cells always come last. Text is sorted the way the document's language sorts it, so in a Swedish document *å*, *ä* and *ö* come after *z*. Each row moves as a whole, with its formatting and its formulas, and one **Ctrl+Z** puts everything back. To sort by more than one column, or with capital letters after small ones, use `grind sheet sort` (section 8). Words that have a rank of their own, such as slow, usable, good and excellent, can be sorted by it too: write them in cells from first to last, and name those cells with `--order`, as in `grind sheet sort tools.ods A1:D20 C:desc --order C=F1:F4`. Words that are not in the list come after those that are.

**Formatting as a table. Format as Table…** in the context menu does several things in one step (Figure 6): it adds the filter buttons, shades every other row, can add a **totals** row under the table with a sum, average, count, minimum or maximum for each column, and gives the range a name such as `Table1`, which formulas can use. Everything it adds is ordinary formatting, so you can change any part of it afterwards. One **Ctrl+Z** undoes all of it.

![A table with a merged title, filter buttons, banded rows, a totals row, a conditional-format rule and checkboxes](user-guide.images/img-fd2f8f7ddf78c4f2.png)*Figure 6: A table with a merged title, filter buttons, banded rows, a totals row, a conditional format and checkboxes*

## **3.21 Conditional formatting**

A **rule** draws cells differently while a formula is true: for example, every quantity over 10 in yellow, or a whole row in green once it is paid. Select the cells, right-click and choose **Conditional Formatting…**. Write the condition for the top-left cell, such as `=B3>10`, and pick how the cells should look; grind moves the condition to every other cell the way filling moves a formula. A cell can have several rules, and the first one that holds is the one you see. The same dialog lists the sheet's rules and removes them.

In the terminal the commands are `:rule yellow =B3>10`, `:rules` and `:rule!`; in the browser the palette lists them under **Rules**.

**Data bars** put a bar behind each number, as long as the number is large, so that you can compare a column at a glance. Click any number of a table and choose **Data Bars…** from the context menu of the cell or of the column's letter: the bars are for the whole column, without its heading and its totals. Select cells in several columns, and each of them gets bars of its own. In GNOME and the browser there is a button too, and on Windows and a Mac the command is also in the Format menu.

The choices open beside the cells, and each one shows in the sheet at once. First come the colours, drawn as the bars they make. The rest is under them, in GNOME and the browser behind **More Options**:

- **Gradient** fades the bars towards their end; without it they have one colour from end to end.
- **Show the Numbers** is on; without it a cell shows its bar alone.
- **One Scale for All Columns** measures the selected columns together, so that a bar in one can be compared with a bar in another.
- **Custom Colour** and **Negative Numbers** take any other colour. The bars of negative numbers point the other way.
- **Bars Start** moves the start of the bars to the middle of the cell or to its left edge. There you can also set how long the shortest and the longest are, in percent of the cell.
- **Shortest Bar** and **Longest Bar** say what the two stand for: a number, a percentage, a percentile or a formula such as `=D1`. Otherwise the bars start at zero and the largest number has the longest one.

To change the bars later, select any of their cells and choose **Data Bars…** again. **Remove Data Bars** takes them away.

In the terminal `:data-bar` opens the same choices in a pane: up and down move, Enter and the left and right arrows choose. `:data-bar teal, to 500, solid` says them in words instead, for every selected column. On the command line `grind sheet data-bar` has an option for each. LibreOffice shows the same bars, and the ones in an Excel workbook come across when you open it.

## **3.22 The scratch calculator**

For a calculation that does not need a spreadsheet yet, open the **scratch calculator**: the calculator button in the header bar, or **Scratch Calculator** in the main menu. Type one formula a line, without the `=`; each line shows its result as you type. A line can name itself, and any line can use an earlier one by its name or by its number, `#3`:

```
#1   vat = 19%            19%
#2   net = 1200 EUR       1,200.00 €
#3   net*(1+vat)          1,428.00 €
#4   #3/12                119.00 €
```

Currencies are written by their code, before or after the number, and a result keeps its currency; adding euros to dollars is refused. **Tab** completes the names your lines define and the functions. When the sums outgrow the calculator, **Open as Spreadsheet** turns it into a sheet: one row a line, every name a named cell, every `#3` a cell reference, all of it computing the same values.

In the browser, the calculator button is over the spreadsheet; on Windows it is **Tools ▸ Scratch Calculator…**, on the Mac **Edit ▸ Scratch Calculator…**, and in the terminal `grind-tui --tape` or `:tape`. On the command line, `grind calc` takes the lines as arguments and `--save` writes them as a spreadsheet:

```
$ grind calc 'vat = 19%' 'net = 1200 EUR' 'net*(1+vat)'
$ grind calc 'vat = 19%' 'net = 1200 EUR' 'net*(1+vat)' --save quote.ods
```

`grind calc --open quote.ods` reads a saved calculator back, and so does **Open Tape…** in every window.

## **3.23 Good spreadsheet habits**

In his talk *You Suck at Excel* (2015), Joel Spolsky collects the habits that make spreadsheets reliable, and the features that support them. Most of them are built into grind, often so that the habit takes no effort at all.

| The advice | How to follow it in grind |
| --- | --- |
| See every formula at once, not only the results | **Show Formulas** in the View menu, or `grind sheet view --formulas` |
| Colour inputs and formulas differently | **Show What Each Cell Is** marks every cell as an input, a calculation or a label (section 3.12). It is worked out from the document, so it is never out of date and nothing has to be coloured by hand. |
| Make sure a column is really one formula | **Check the Document** (**F8**) finds the cell that breaks the pattern of the formulas around it, and says what it computes instead |
| Use `$` where a reference must not move | **F4** cycles the `$` markers (section 3.4) |
| Give inputs names | **Name This Range…** and **Extract a Number into a Named Cell…** (section 3.18) |
| Prefer `INDEX` and `MATCH` to `VLOOKUP` | Both, and `XLOOKUP` and `XMATCH` |
| Fill with the keyboard and the fill handle | **Ctrl+D**, **Ctrl+R**, **Ctrl+arrow** to the edge of the data, and a dragged fill handle that continues a series (section 3.7) |
| Paste values, or combine them | **Copy Value**, **Replace Formulas with Values**, and **Paste Special** (section 3.7) |
| One fact per cell | **Check the Document** warns about a number with its unit typed into the cell (section 3.14) |
| Make tables of your data | **Format as Table…** and **Filter Rows** (section 3.20) |
| Round money with `ROUND` | `ROUND`, as the standard defines it, and a format never changes the value it shows |

Some of the talk's advice does not apply. grind does not offer Goal Seek or pivot tables. Excel's references to table columns, such as `Orders[Total]`, have no form in ODF; a named range over the column says the same. There is no R1C1 view either: **Check the Document** does the comparing it is used for.

## **3.24 Printing and PDF**

**Export PDF…**, **Print Preview** and **Print…** in the main menu put a spreadsheet on paper; in the browser they are in the command palette, and on Windows and a Mac in the **File** menu, the Mac showing the pages in its print panel. In the terminal they are `:pdf` and `:print`, and on the command line `grind sheet export-pdf book.ods book.pdf`, which takes `--sheet` for one sheet and `--paper` for another paper.

grind prints what the document says it prints, on the pages LibreOffice would: its print ranges, page breaks, paper and margins, scale, header and footer. A document that says nothing of it prints every sheet on A4, with the sheet’s name above the cells and the page number below. Hidden sheets are left out, and so are gridlines, unless the document asks for them.

Two commands beside **Print…** change what is printed. Both go by the selected cells, and choosing one again takes it back:

- **Print Only the Selection** leaves the rest of the sheet off the paper: the columns with your notes, or the working beside a table.
- **Repeat Rows on Every Page** prints the selected rows, usually the heading row, at the top of every page, so that a long list can be read on its second page too. With whole columns selected, it repeats those at the left instead.

In the terminal the two are `:print-range` and `:print-repeat`. On the command line, `grind sheet print-range book.ods A:F` prints the first six columns however long they grow, and `grind sheet print-repeat book.ods 1` repeats the first row; `--clear` with a sheet’s name takes either back. The document keeps both, and LibreOffice prints by them too.

**Note:** The paper, the margins, the scale and the header of a spreadsheet cannot be changed in grind yet. Set them in LibreOffice, and grind keeps them and prints by them.

# **4. Working with text documents**

## **4.1 Blocks**

A text document is a sequence of **blocks**. A block is a paragraph, a heading or a list item. **Enter** ends a block and starts a new one, and **Backspace** at the start of a block joins it to the one before.

Choose a block's kind from the box at the left of the toolbar, or with the keyboard:

| Keys | Block kind |
| --- | --- |
| Ctrl+0 | Paragraph |
| Ctrl+1, Ctrl+2, Ctrl+3 | Heading 1, 2, 3 |
| Ctrl+L, Ctrl+Shift+L | Bulleted list, numbered list |

The box also offers Title, Subtitle and Headings 4 to 6. With several paragraphs selected, all of them change, and one Ctrl+Z puts them back. Press **Tab** at the start of a list item to indent it one level, and **Shift+Tab** to bring it back.

**Bulleted List** and **Numbered List** switch the whole list the cursor is in and leave the lists nested in it as they are. Numbers follow as you add, move and delete items, and you never type them yourself. On Windows the two are under **Format ▸ Paragraph Style**, on a Mac in the **Format** menu, in the browser in the command palette; in the terminal they are `:li` and `:ol`, and on the command line `grind text list`.

Headings make up the document's outline. The outline pane beside the page lists them and marks the section the cursor is in; choosing a heading takes you there. **F9** shows or hides the pane. Drag a heading onto another to move its section, with everything under it, to that place; one Ctrl+Z puts it back. On Windows, use Move Up and Move Down in the Outline dialog; in the browser, Move section up and Move section down in the command palette; in the terminal, J and K in :outline.

## **4.2 Formatting text**

Select text and use the toolbar or the keys:

| Keys | Format |
| --- | --- |
| Ctrl+B | Bold |
| Ctrl+I | Italic |
| Ctrl+U | Underline |

The toolbar also has strikethrough, code, the font and the size, the text colour and the highlight colour, and **Clear**, which removes direct formatting. A button that looks pressed tells you the selection already has that format.

On Windows the command bar holds bold, italic, underline, the font and the size, with the rest behind **…**; on a Mac the inspector holds them. Section 2.9 shows where each is, and the pane that says what is selected.

**Formatting as you type.** You can type formatting the way many people do in plain text. When you type `**bold**`, the asterisks disappear and the word is bold. The same works for:

| You type | You get |
| --- | --- |
| `**word**` | **bold** |
| `*word*` | *italic* |
| `__word__` | underline |
| `~~word~~` | strikethrough |
| `` `word` `` | code |
| `#`  at the start of a line | a heading |
| `-`  or `1.` at the start of a line | a list item, with a bullet or a number |

One **Ctrl+Z** takes back the whole formatted word. Press Enter on an empty list item to end the list; in a nested list, each Enter steps out one level.

Quotes, dashes and dots are set as you type, too. A straight quote becomes the quotation marks of the paragraph’s language: “…” in English, „…“ in German, «…» in French. Two hyphens become an en dash (–) and three dots an ellipsis (…). Code is left as typed. If you wanted the characters as typed, press **Ctrl+Z** once.

## **4.3 Tables and pictures**

Ctrl+Shift+T inserts a table. Click a cell to type in it; a cell can hold several paragraphs. A table copied from a spreadsheet, a web page or another word processor pastes as a table, and cells selected across a table copy as one, so they paste into a spreadsheet as cells.

A long table reads better when its headings are on every page. Right-click in it and choose **Repeat Header Row** (on Windows and the Mac it is in the Format menu too): its first row then stands at the top of every page the table goes on over, and choosing it again stops that. The terminal says `:header-row`, and on the command line `grind text table-header` marks as many rows as you ask for.

The columns start out equally wide. To change that, drag the edge between two of them: the table keeps its width, and the next column takes what the first one gives. **Equal Column Widths**, on the same right-click menu, makes them alike again. The terminal says `:column-width 1 3cm` and `:equal-columns`, and on the command line it is `grind text table-width`.

To make one cell of several, for a heading over two columns say, select from the first to the last, right-click and choose **Merge Cells**. What they held follows each other in the merged cell, and empty cells leave nothing behind. **Unmerge Cells** makes them several again, with everything in the first one. The terminal says `:merge` and `:unmerge`, and on the command line it is `grind text table-merge`.

To put in rows or columns, right-click in the table and choose **Insert Rows Above**, **Insert Rows Below**, **Insert Columns Left** or **Insert Columns Right**; **Delete Rows** and **Delete Columns** take them out. Each does as many as you have selected. New ones look like their neighbours, a merged cell in the way grows or shrinks, and the table keeps its width. In the browser they are called **Insert table rows above** and so on. The terminal says `:insert-rows`, `:insert-cols-right`, `:delete-rows` and the like, and on the command line it is `grind text table-insert` and `grind text table-delete`. A document with a table that calculates refuses them, because its formulas would come to mean other cells.

**Ctrl+Shift+I** inserts a picture from a file. Give each picture **alternative text** with **Ctrl+Alt+A**. Screen readers speak it, and it stands in for the picture where the picture cannot be shown. To swap a picture for another, right-click it and choose Replace Picture… (Replace Image… on the Mac): the new one keeps the old one's width and alternative text. Click a picture in the Linux word processor to select it: drag it to move it to another place in the text, or drag one of its handles to resize it. A corner keeps its shape; hold Shift to stretch it. Delete removes it.

**Pictures side by side.** Insert a table and put a picture into each cell, with captions in the row above or below. A picture is made as wide as its column, in LibreOffice too. Exported as Markdown it is an ordinary table, which GitHub and most other places show as pictures in a row.

## **4.4 Going to a place**

**Ctrl+G** goes to an address. **Ctrl+F** searches. A place in a document can be named three ways:

| Address | Means |
| --- | --- |
| `p12` | The twelfth block |
| `#intro` | The block with the bookmark *intro* |
| `§2.1` | The first subsection of section 2 |

**Tip:** A bookmark or a section address keeps pointing at the same place when you edit above it. A block number does not.

## **4.5 Pages, print preview and PDF**

You write on the pages as they will print: the window shows each page with its margins, header and footer, set exactly as the PDF sets it, so what you see is what comes out of the printer. The status bar says which page the cursor is on. **Ctrl** with the mouse wheel, **Ctrl++** and **Ctrl+-** zoom, and the zoom button on the status bar offers **Fit Width** and **Actual Size**.

**Ctrl+Enter** starts a new page at the cursor; **Backspace** at the start of that page joins it to the one before. **Page Setup…** chooses the paper, the orientation and the margins. Print preview shows the pages before they print (Figure 7).

![Print preview of a letter on A4](user-guide.images/img-95ee2aa24c691b3f.png)*Figure 7: Print preview of a letter on A4*

| Keys | Command |
| --- | --- |
| Ctrl+Shift+O (Ctrl+Shift+P on Windows) | Print preview |
| Ctrl+Shift+E | Export as PDF |
| Ctrl+P | Print |

**Note:** The pages are those the document states: the paper size, the margins, and the header and footer with their page numbers. A document that states no page is printed on A4. grind prints only on the international ISO paper sizes, such as A4 and A5.

The PDF includes an outline based on the document headings and is tagged for screen readers. It is a PDF/A file, the form archives keep, which every PDF viewer opens. A character none of the fonts has prints as an empty box.

## **4.6 Headers, footers and letterheads**

A document's header and footer are printed on every page. A page number or a page count in one shows the right number on each page.

A document can use different pages for different parts. A letter template, for example, can put a full letterhead on the first page and a short header on the pages after it, and draw fold marks at the edge of the paper. grind prints all of these as the template describes them. Section 9.2 shows how to fill such a template automatically.

## **4.7 Markdown**

Markdown is a plain-text notation for headings, lists and emphasis. A `.md` file opens as itself, and **Ctrl+S** saves it back as Markdown, to the same file. Only the paragraphs you changed are written anew: the rest keeps its exact lines, so comparing the two versions shows just your edits. What grind does not show as formatting, such as raw HTML, front matter or link definitions, appears in a monospace face as the text it is and is saved exactly as it was. In a table cell, `<br>` is a line break. A Markdown document has no paper, so the windows show it in one column that follows the width of the window, without page setup or print preview; exported as a PDF or printed, it is set on pages. Markdown has no underline, colour, font size or bookmarks, so a Markdown document does not offer them, and the command line refuses them; to use them, save a copy as an ODF document with **Save As**.

A picture you insert from the folder of the Markdown file, or from a folder in it, is linked where it is, so the document shows the new one when you replace that file. A picture from anywhere else is copied into a folder next to the document, named after it: notes.images for notes.md. The browser is not told where a picture is and puts it into the file itself.

In an ODF document, **Import Markdown** inserts a Markdown file into the document you have, and **Export Markdown** (**Ctrl+Alt+S**) saves the document, or the selection, as a Markdown file. Pictures are written as files in a folder next to it.

## **4.8 Word documents**

A Word document (`.docx`) opens as a new, unsaved text document. Headings, lists, tables, pictures, headers, footers and the page come across. A message names anything that does not, and Import Report lists all of it. Save the result as an ODF document.

## **4.9 Moving and deleting paragraphs**

Right-click a paragraph and choose **Move Paragraph Up** or **Move Paragraph Down** to swap it with its neighbour, or **Delete Paragraph** to remove it. With several paragraphs selected, they move or go together. Each is one step for **Ctrl+Z**. A heading moved this way leaves its section behind; to move a whole section, use `grind text move` (section 8.3).

## **4.10 Links and bookmarks**

Select some text and press Ctrl+K to make it a link, or to change or remove the link that is there. A link goes to a web address, such as `https://example.org`, or to a bookmark in the same document, written `#name`. Ctrl+click a link to follow it: a web address opens in your browser, and a bookmark takes you to its place. A plain click puts the cursor in the link, so you can still edit its text. With nothing selected, Ctrl+K puts the address you type in as its own link. On Windows, Insert ▸ Link… (Ctrl+K) and Remove Link do the same, and the command bar offers them; on a Mac they are in the Insert menu, with Cmd+K; in the browser, Link… is in the command palette, and in the terminal it is :link address; on the command line it is grind text link.

A bookmark names a place. Right-click a paragraph and choose Bookmark Here… to give it one. Show Bookmarks (Ctrl+Shift+N) marks where each bookmark is, since a bookmark takes up no room in the text. Go to Address (Ctrl+G) goes to a bookmark by its name.

Links and bookmarks carry over into an exported PDF: a link to a bookmark goes to its page, and a web address opens.

## **4.11 Footnotes**

Footnotes and endnotes in a document from another program are shown and printed where they belong, a footnote at the foot of its page. In every window, Insert Footnote… and Insert Endnote… ask for a new note’s text and cite it at the caret, and Edit Note… changes the text of the note numbered at the caret or just before it, a line per paragraph (only the GNOME window asks for more than one line, so elsewhere a note of several paragraphs is changed with `grind text set`); in the terminal they are `:footnote`, `:endnote` and `:note`; the words you do not change keep their formatting. On the command line, `grind text note letter.odt p12+40 "See page 4."` cites a new footnote at p12+40, numbered with the others, and `--endnote` makes it an endnote. A place in a note is the place of its number, a slash and the place in the note: `grind text type letter.odt p12+40/p1+0 "See "` types at the start of the note numbered at p12+40, and `get`, `set`, `erase`, `split` and `format` take such a place too. `grind text find`, `spell`, `grammar` and `lint` read the notes too and print a finding in one as such a place, and `replace` changes their text. The word count counts their words as well. A note holding a field, a picture, a link or a list is not changed. You can change the text around one: its number moves with the text, and deleting the number deletes the note. The notes are then numbered again, each kind on its own, as LibreOffice numbers them; a note with a sign of its own, such as \*, keeps it. Opening a document or typing beside a note changes no number. `grind text notes` lists every note, where it is cited and what it says. Exported as Markdown, each note is cited as `[^1]`, numbered in the order they are cited, and its text follows the document’s.

## **4.12 A table of contents**

A table of contents lists the headings with the pages they are on, and each entry is a link to its heading. grind makes one from the headings, so you never type it, and makes it again when they change. The front of this guide is one.

Insert and update it from the command line. The first command puts a table of contents before the third block, listing headings down to level 3; `--levels` and `--title` change how deep it goes and what it is called. The second brings every table in the document up to date after you edit the headings.

```
$ grind text contents report.fodt p3
$ grind text contents report.fodt
```

The windows show and print it like the rest of the document, and an exported PDF always has the right page numbers, even when you have not updated it. LibreOffice shows it as its own and can update it too.

## **4.13 Checking a text document**

Check the Document (F8) lists what may be wrong, and choosing a row takes you there: a heading that skips a level, such as a Heading 3 right after a Heading 1, a link to a bookmark that does not exist, a style name the document never defines, a misspelt word and a grammar finding. It can also point out formatting done by hand: a bold or large line that looks like a heading but is not one, so the outline and the table of contents leave it out, and paragraphs formatted as a whole where a style would do. Those are hints, shown when you ask for them: Hints in the GNOME window, `:lint hints` in the terminal, `--hints` on the command line. `grind text lint` finds the same from the command line.

The status bar shows the number of words and how long the document takes to read, and while text is selected, how many words the selection holds. Word Count in the main menu adds the paragraphs, headings and characters. Show the Source (Ctrl+Shift+U) shows the whole document as plain text, one line per paragraph, and choosing a line takes you to that paragraph.

Focus Mode hides everything but the page: the bars and the side panes go, the window fills the screen, and the line you are typing stays in the middle of it. Press F11 or choose Focus Mode in the View menu (View ▸ Focus Mode on Windows); on a Mac choose View ▸ Focus Mode (⌥⌘F), in a browser choose Focus mode in the command palette, and in the terminal type :focus. The same key or command brings everything back, and in a browser Esc does too.

# **5. Spelling and grammar**

Spelling is checked as you type in text documents and spreadsheet cells. Words that are not in the selected dictionaries have a red wavy underline. The word you are typing is checked after you finish it.

## **5.1 Languages**

grind checks English (US), German, French, Spanish, Italian, Portuguese (Portugal) and Polish.

Unless you choose otherwise, spelling is checked in **All languages**: a word is right if any of the seven dictionaries knows it, so a French name in an English letter is not marked. Suggestions come from the document's main language: the one the document states, or else the one most of its words are in.

To check in one language alone, or to turn spelling off, use the **language picker** at the right-hand end of the status bar. It says **Spelling: all** for all languages, one language as in Spelling: DE, or Spelling: off; click it to choose. In the terminal it shows the command that changes it, `:spell all` or `:spell de`. It is about your text alone. **Languages…**, at the end of its list, opens the page of Preferences that has every language setting: what menus and messages are in, what spelling is checked in for text documents and for spreadsheets, and what grammar checks. You can also open it from the menus:

- In the GNOME windows, **Languages…** is in the main menu. **Check Spelling** in the spreadsheet window’s View menu (the eye button) turns spelling on and off (**Shift+F7**).
- On Windows, it is in the Tools menu, and on the Mac in the Spelling menu.
- In the browser, the command palette lists **Languages…**. For spelling alone it has **Spelling: all languages**, **Spelling: off** and one entry for each language.
- In the terminal, `:languages` shows the same settings and how to change each. For spelling alone, type `:spell de`, `:spell auto` (all languages) or `:spell off`.

The selected spelling language applies to all documents of that type until you change it. The setting is stored on your computer, not in the document. Turning spelling off keeps it off until you choose another setting.

## **5.2 Correcting a word**

Right-click a misspelt word. The menu lists suggestions; choose one to replace the word. **Ignore All** accepts the word until you close the program. **Add to Dictionary** keeps it in your own word list for good.

![The command palette in the browser, listing the spelling commands](user-guide.images/img-5fb8e7ea9fbd8eac.png)*Figure 8: The browser's command palette, listing the spelling commands*

In the browser you can also put the cursor in the word and press **Ctrl+K (Figure 8)**: the palette lists the suggestions, **Ignore** and **Add to your dictionary**, and **Go to the next misspelling**. The browser fetches a language's dictionary the first time it needs it, so the first check in a language takes a moment.

**Note:** In a spreadsheet only typed text is checked: never a number, a date or the result of a formula.

## **5.3 Your personal dictionary**

Words you keep with **Add to Dictionary** go into your **personal dictionary**. It holds for every document and every language, and it is never written into a document. To see it, remove a word or add one by hand, open **Personal Dictionary…**: in the word processor it is in the **Spelling** submenu, in the spreadsheet window in the View menu and under the language picker. In the browser the palette has **Spelling: your dictionary…** and **Spelling: add a word to your dictionary…**. In the terminal, `:dict` lists the words, and `:dict add word` and `:dict rm word` change the list. From the command line:

```
$ grind words
$ grind words --add Hunspell
$ grind words --remove Hunspell
```

The windows, the terminal and the command line share one list, kept in a file of yours (`~/.config/grind/words`). The browser keeps its own.

## **5.4 Grammar**

The built-in grammar checker looks for common errors in English and German, including repeated words, commonly confused words, missing commas and extra spaces. It checks each paragraph using the language detected in that paragraph. Grammar checking is on by default and runs on your computer.

A finding gets a blue wavy line (Figure 9), and a suggestion about style a dotted one (the Mac marks them with green dots). Right-click it: the menu starts with what is wrong and what it could be instead, and choosing one replaces the text. **Ignore Rule** stops that kind of finding from being reported, in every document, until you report it again (section 10).

![The word processor window, with grammar findings underlined in an English and a German paragraph](user-guide.images/img-3f411aab71b6ae42.png)*Figure 9: Grammar findings underlined in an English and a German paragraph*

**Style suggestions** flag wordy phrases, repeated intensifiers and sentences longer than 40 words. They are off by default.

- In the word processor window, the main menu has a **Spelling and Grammar** submenu with **Check Grammar**, which turns grammar on and off, and **Style Suggestions**.
- On Windows, the Tools menu has **Check Grammar** and **Grammar Style Suggestions**, and **Ctrl+F7** goes to the next finding.
- On the Mac, the Spelling menu has **Check Grammar With Spelling**, **Grammar Style Suggestions** and **Next Grammar Finding** (**Option+Cmd+;**).
- In the browser, the palette has **Grammar: check**, **Grammar: off** and **Grammar: style suggestions too**. With the cursor in a finding, **Ctrl+K** lists its replacements and **Ignore this rule**.
- In the terminal, `}` and `{` go to the next and previous finding and show what is wrong on the status line; `:fix 1` takes the first replacement. `:grammar off`, `:grammar on` and `:grammar style on` are the switches.

Your choices are remembered for every document, and are on the Languages page of Preferences too (section 5.1).

# **6. Using grind in a terminal**

`grind-tui` runs in a terminal and uses a vi-style keyboard with separate **modes** for navigation, typing, selection and commands.

| Mode | For | Enter it with |
| --- | --- | --- |
| Normal | Moving around | **Esc** |
| Insert | Typing | `i` |
| Visual | Selecting | `v` |
| Command | Commands | `:` |

The title bar at the top shows the document and its sheets or headings. The status bar at the bottom shows the mode, your position and whether there are unsaved changes. While a large file opens, the status bar says so; **Esc** stops and goes back to the document that was open.

## **6.1 Normal and Visual mode**

| Key | What it does |
| --- | --- |
| `h` `j` `k` `l` or the arrows | Move |
| `i` | Start typing |
| `v` | Start selecting |
| `y` | Copy the selection |
| `p` | Paste |
| `d` or `x` | Delete |
| `u` | Undo |
| `n`, `N` | Next and previous search match |
| `]`, `[` | Next and previous misspelt word |
| `*` `/` `_` `~` (Visual mode) | Bold, italic, underline, strikethrough |

## **6.2 Commands**

Type `:` and a command, then **Enter**.

| Command | What it does |
| --- | --- |
| `:w` | Save |
| `:q` | Quit; `:q!` quits without saving |
| `:wq` | Save and quit |
| `:help` | Show help |
| `:find word` | Search |
| `:s/old/new/` | Replace (spreadsheet) |
| `:recalc` | Recalculate (spreadsheet) |
| `:roles` | Mark what each cell is (spreadsheet) |
| `:outline` | List the headings (text) |
| `:table` | Insert a table (text) |
| `:mark name` | Set a bookmark (text); :link address links the selection, :link! unlinks it |
| `:pdf` | Export as PDF |
| `:spell` | Show the spelling language; `:spell de` chooses one |
| `:fix 1` | Replace a misspelt word with the first suggestion |
| `:lint` | Check the document |
| `:source` | Show the document as plain text |

## **6.3 More commands**

| Command or key | What it does |
| --- | --- |
| `}`, `{` | Next and previous grammar finding (text) |
| `:grammar off` | Grammar off; `:grammar on`, `:grammar style on`, and `:grammar ignore` for the rule at the cursor (text) |
| `:dict` | Your personal dictionary; `:dict add word`, `:dict rm word` |
| `:move p12` | Move this block before p12 (text) |
| `:print` | Print the document, through the system’s `lp` |
| `:print-range`, `:print-repeat` | Print only the selection; repeat its rows on every printed page (spreadsheet) |
| `:merge`, `:unmerge` | Merge the selected cells, or undo the merge |
| `:comment text` | Put a comment on the cell; `:comment` reads it, `:comment!` removes it (spreadsheet) |
| `:link address` | Link the text of the cell; `:link` reads the address, `:link!` removes it, `:follow` goes there (spreadsheet) |
| `:accept red, green` | Say what may be typed into the selected cells, `1..5` for example; `:accept` reads the rule, `:accept!` removes it. `:choose` lists what the cell offers (spreadsheet) |
| `:insert-rows`, `:delete-rows` | Put rows into a sheet, or a table of a document, and take them out; also `:insert-rows-below`, `:insert-cols`, `:insert-cols-right` and `:delete-cols` |
| `:hide`, `:show` | Hide or show the selected columns; `:hide rows` and `:show rows` for rows |
| `:rotate up` | Turn the text: `45`, `up`, `down` or `none` |
| `:filter` | Filter buttons over the table; again to remove them. With words after it, as in :filter cafe, only the rows with those words in the cursor's column stay, and :filter > 5000 keeps the numbers above 5000 |
| `:format-table --totals` | Format the table, with a totals row |
| `:rule yellow =B3>10` | A conditional format; `:rules` lists them, `:rule!` removes them |
| `:data-bar teal` | Bars behind the numbers of the selected cells; `:data-bar` alone opens a pane to choose them, `:data-bar!` removes them (spreadsheet) |
| Space | Tick or untick a checkbox |
| `:welcome` | Back to the welcome pane |

y copies to the system clipboard as well, in terminals that allow it, so you can paste into other programs. :help lists every command, and ↑ and ↓ on the command line bring back the ones you ran lately.

If the terminal closes or grind stops before you saved, start grind-tui without a file. It offers your unsaved work first: Enter goes on with it, and x discards it. Then save it as usual. When you leave with :q! your changes are discarded, and nothing is offered later.

# **7. Using grind in the browser**

![A spreadsheet in the browser](user-guide.images/img-97d430c47076b6bd.png)*Figure 10: A spreadsheet in the browser*

The browser version is a web page with no menus (Figure 10). It has one bar with **Open…**, **Save** or **Download**, undo and redo, and **Commands**, which opens the command palette. A second bar holds the formatting tools for the kind of document that is open. A spreadsheet adds the formula bar and the sheet tabs. A right click opens a menu for what you clicked: cells, a row number, a column letter, a sheet tab, a chart, the sum in the status bar, a word or a picture. Hold Shift to get the browser's own menu.

It works on a phone too: the bars scroll sideways, a finger scrolls the spreadsheet and two fingers zoom it, a second tap on a cell edits it, and a text page fits the screen and takes the phone's keyboard.

## **7.1 The command palette**

Press Ctrl+K, or click Commands, type a few letters of what you want, and press Enter. The palette holds every command that has no button, and before you type anything it lists the commands you ran last first. It is also the way to go somewhere: type an address such as B12 or p12, the name of a sheet, a named range, a heading or a bookmark.

## **7.2 Opening and saving**

Click **Open…**, or drop a file anywhere on the page. What happens next depends on the browser, and the button says which it is:

- In Chrome and Edge, **Save** and **Ctrl+S** write to the file you opened. The browser asks once whether the page may change it. Save on a new document asks where to put it.
- In Firefox and Safari a web page cannot write to your files, so the button says **Download** and puts a copy in your downloads folder. It says so in Chrome and Edge too when the page's address starts with `http://` and is not on your own computer.

An imported workbook, Word document or CSV file is a new document, and the file it came from is never written over. The words beside the document's name say what has become of it, such as **Not saved yet**, **Edited** or **Saved to your computer**. Click the name of a document that is no file yet to change it. The small arrow beside the button has the other ways to save. The **×** closes the document, and asks first when there are changes you have not saved. When grind serves the page from a folder of your documents, **Save** writes to that folder instead (section 7.4).

**If the tab closes before you saved**, nothing is lost: the browser keeps your unsaved work, and the start page offers it under **Not saved**. Click it to go on, or **Discard** it. This does not replace saving. The browser forgets it when you clear the page's data or close a private window, and does not keep documents larger than about 3.5 MB.

**Note:** The browser processes documents locally. It does not upload a document when you open or download it, unless grind serves the page from a folder of your documents (section 7.4). Your settings (**Preferences** in the palette), your personal dictionary, recent documents and unsaved work are stored in the browser; clearing the page’s data removes them.

## **7.3 Shortcuts and recent documents**

**F1** lists the page's keyboard shortcuts. What the windows do from menus is in the palette: for example **Merge cells**, **Hide row(s)**, **Rotate text up**, **Filter rows**, **Format as table**, **Format as table with totals…**, **Conditional format for the selection…**, **Change the chart…** and the **Grammar** commands (section 5.4).

The page keeps a copy of the last four documents you opened or saved, up to about 750 KB each, in the browser's storage. The welcome pane lists them, and in the palette they are **Open** and the document's name. **Forget the recent documents** removes them.

**With a screen reader.** In the browser and in the GNOME, Windows and Mac apps a spreadsheet is a table the screen reader can read: move with the arrow keys, and it says the cell, its row, and its column with the heading you gave it, such as “B, Amount”. It also says when a formula made the value, and reads a comment, a link and what may be typed there. Freeze the heading row, or keep your headings in the first row, and grind knows which row they are.

## **7.4 Keeping your documents in one place**

The browser version can also be served by grind itself, from a folder of your documents. Then the page opens those documents and saves them back where they are, in every browser:

```
grind serve ~/Documents
```

**What you need installed.** The page comes with the .deb and .rpm packages of the grind command, so on Linux this works straight after installing one of them; the page is why that package is about 20 MB. Homebrew, the Windows installer and the plain downloads bring the command without the page. There, grind serve says that no browser version is installed. Use a container instead (section 7.5), or build the page from the source code and name its folder with --page.

Open `http://127.0.0.1:8080/` in your browser. The page lists every spreadsheet and text document in the folder and below it (`.ods`, `.fods`, `.odt`, `.fodt`) on its welcome pane under **On this server**. Click one to open it. **Save** and **Ctrl+S** write it back to its file, and the words beside its name say **Edited** or **Saved on the server**. `--port` picks another port, and `--port 0` picks a free one and prints it.

The documents stay ordinary files. The windows, the terminal and the command line open the same files, and a change made in any of them is what the page sees next. While a document is open in the page, no `grind` command writes over it: the command says where it is open and changes nothing, until you close the document there. After a tab that went away without closing it, that takes three minutes at most.

**Searching.** Type into **Search every document** above the list and press Enter. The page lists every place where the text appears, under the name of the document, and a click on a place opens the document there. It does not mind upper and lower case. In a spreadsheet it looks at what was typed, so at a formula rather than at its result. **All documents** goes back to the list. On the command line, `grind search ~/Documents ferry` does the same.

**Checking.** The button **Check every document** looks for the problems that `grind lint` reports, in all the documents at once: formulas that read empty cells, links that lead nowhere, misspelt words. The list works like that of a search.

**When two people save.** Several people can work in one document, each in their own browser. When somebody else saves it and you changed nothing, the page shows the new version by itself. When you did, it says who saved and offers **Merge now**. If you just save, the two versions are put together: what only one of you changed is kept, from both.

Where both of you changed the same cell or paragraph, the page shows the two and asks which one stays. **Save mine as a copy…** keeps yours under a name of its own instead, and **Not now** leaves everything as it is, with yours still unsaved. When somebody inserted, removed or moved rows, columns or sheets meanwhile, the question is about the whole document. The page learns of a change made by another program when you save, and merges it the same way.

**A new document.** Save asks what to call it, suggesting the title the document has, and puts it in the folder. A document you opened from your computer goes into the folder the same way, under the name it has. From then on Save just saves.

**Copies, names and deleting.** The small arrow beside Save has **Save as…**, which stores the document again under another name, **Download a copy** and **Earlier versions…**. Click the document's name to rename it. A name can have folders in it: trip/packing puts the document in the folder trip, which is made when it is not there, and a name alone puts it back at the top. The page lists the documents of each folder under its name. **Delete from the server…** in the command palette (**Ctrl+K**) moves it into the folder's `.grind/trash/`, which keeps it. The **×** beside the name closes the document and goes back to the list. **Open…** offers both places: a file from this computer, or a document from the folder.

**A link to a document.** Use **Copy link** in the command palette to copy an address that opens the document you have open, to send or to bookmark. Whoever follows it can read and change the document, so it works for people who can reach your server, and for nobody else. Renaming the document in the page keeps the link.

**History.** With `grind serve --history ~/Documents`, every save is kept: the folder becomes a git repository, unless it is in one already, and each save is a commit. A file another program changed is kept as it was found before a save replaces it. If git or one of its hooks takes longer than 30 seconds, the document is saved all the same, the page says that it is not in the history yet, and the next save adds it. **Earlier versions…** lists the versions, newest first. **Version:** opens one as a copy in the page, and **Restore:** makes it the current version again, as a save of its own. Your other git tools see the same history. This needs git installed.

**Only on this computer.** `grind serve` answers on `127.0.0.1` and nowhere else, so no other computer can reach it, and it refuses requests made by other web pages. To use it from another device, put a reverse proxy you run yourself in front of it, and tell grind the name it is reached under with `--host`. Section 7.5 has one ready to run.

**Who saved what.** When several people use one server, each with a login, **Earlier versions…** can say who saved each version. Start `grind serve` with `--user-header` and the name of the header in which the reverse proxy says who logged in, for example `--user-header Remote-User`. The page then shows the name you save as above the list of documents, and a save that comes without a name is refused. grind believes that header, so the proxy has to replace whatever a browser sends under its name. Section 7.5 has this set up.

Without `grind serve`, the page works exactly as before: everything in sections 7.1 to 7.3 needs no server.

## **7.5 Running it in a container**

There are two images. Choose by where you want your documents to be:

|  | `grind-web-static` | `grind-web-server` |
| --- | --- | --- |
| Documents | Stay on the device of whoever opens the page | Are kept on the server, in one folder |
| Opening and saving | Pick a file; save to it, or download a copy | A list of the documents; Save writes back |
| Earlier versions | None | Every save |
| Login | None, as there is nothing to protect | Required |
| To back up | Nothing | The folder of documents |

Both are published under `ghcr.io/fwilhe2/`. The files named below are in the `deploy` folder of grind's source, and `deploy/README.md` there says more.

**Trying it out.** On Linux, one command serves the folder you are in, as `grind serve --history` does (section 7.4): only this computer can open the page, there is no login, the folder becomes a git repository that keeps every save, and the files stay yours:

```
podman run --rm --network host --userns=keep-id -v "$PWD":/documents:z ghcr.io/fwilhe2/grind-web-server
```

Then open `http://127.0.0.1:8080/`, and press **Ctrl+C** to stop it. With Docker, write `--user "$(id -u):$(id -g)"` in place of `--userns=keep-id`. It needs the computer's own network, because grind answers on 127.0.0.1 only. To open the page from other devices, use the setup with a login below.

**The page alone.** `grind-web-static` is sections 7.1 to 7.3 at an address of your own. The server never sees a document:

```
docker run --rm -p 8080:8080 ghcr.io/fwilhe2/grind-web-static
```

Then open `http://localhost:8080/`. `docker compose -f deploy/static/compose.yaml up -d` keeps it running.

**The page with your documents.** `grind-web-server` is section 7.4 with a login in front. Make the folder, choose a password and start it:

```
mkdir -p deploy/server/documents
hash="$(docker run --rm caddy:2 caddy hash-password --plaintext 'the password')"
echo "GRIND_PASSWORD_HASH='$hash'" > deploy/server/.env
docker compose -f deploy/server/compose.yaml up -d
```

Then open `http://localhost:8080/` and log in as `grind`. The login is one for everybody: whoever has it can read, change and delete every document. To see in **Earlier versions…** who saved what, give each person a login of their own: a line with a name and a password hash under the first one in `deploy/server/Caddyfile`. In `deploy/server/.env` you can also set `GRIND_DOCUMENTS`, another folder, and `GRIND_UID` and `GRIND_GID`, the user the files belong to (1000 by default).

**From your other devices.** At first only the computer it runs on can open the page, because a password sent without HTTPS can be read on the way. If you have a domain name that points to the computer, set `GRIND_HOST` to it in `deploy/server/.env` and add the second file, which gets a certificate and opens ports 80 and 443:

```
docker compose -f deploy/server/compose.yaml -f deploy/server/compose.https.yaml up -d
```

**Versions and backups.** The folder becomes a git repository, and every save is a commit in it, so **Earlier versions…** works as in section 7.4. The versions are in the same folder as the documents, so they do not replace a backup: copy the whole folder somewhere else regularly.

**Podman.** One script runs either image with rootless Podman, only on this computer and without a login, and writes the files as your own user:

```
deploy/podman.sh static                 # the page alone
deploy/podman.sh server ~/Documents     # with a folder of documents; Ctrl+C stops it
```

**Kubernetes.** `deploy/static/kubernetes.yaml` and `deploy/server/kubernetes.yaml` run one or the other, and `httproute.yaml` or `ingress.yaml` makes it reachable from outside the cluster. For the second one, create the login as the top of the file says, put your host name in its `--host`, and back up the volume.

**If you used the image grind-web:** it is no longer published. `grind-web-server` takes its place and opens the same folder or volume; it now needs a login.

# **8. The command line**

Use the command line to inspect, edit, convert and check documents without opening an editor. Commands can also be used in scripts.

## **8.1 The shape of a command**

```
$ grind <area> <verb> <file> [arguments]
```

The area is `sheet` for spreadsheets and `text` for text documents. A few verbs work on any document and find out what it is by reading it: `info`, `lint`, `diff`, `merge`, `convert` and `project`.

**Tip:** Editing commands write changes to the file. Read-only commands display information without changing it. Use `--dry-run` to preview an edit without saving it, `--format json` for machine-readable output, and `--help` for command details.

## **8.2 A spreadsheet from the command line**

This example makes a small spreadsheet, adds a formula and shows the result:

```
$ grind sheet new book.ods
$ grind sheet set book.ods A1 1
$ grind sheet set book.ods A2 '=[.A1]*2'
$ grind sheet recalc book.ods
$ grind sheet view book.ods A1:A2
```

On the command line, formulas are written in ODF's own form, as they are stored in the file: `[.A1]` is the cell A1. The `eval` command tries out a formula without storing it. Give it the cell the formula would sit in, because relative references depend on that; `--trace` shows the value of every part:

```
$ grind sheet eval book.ods A3 '=SUM([.A1:.A2])'
$ grind sheet eval book.ods A3 '=SUM([.A1:.A2])' --trace
```

Other useful commands:

```
$ grind sheet import-csv book.ods data.csv
$ grind sheet export-csv book.ods --delimiter tab
$ grind sheet format book.ods B2:B9 currency
$ grind sheet locale book.ods de-DE
$ grind settings set locale de-DE
$ grind sheet functions
```

## **8.3 A text document from the command line**

```
$ grind text new letter.fodt --from letter
$ grind text import-md letter.fodt notes.md
$ grind text view letter.fodt
$ grind text export-md letter.fodt
$ grind text export-pdf letter.fodt letter.pdf --paper a4
$ grind text preview letter.fodt page1.png --page 1
```

A block is addressed as in the window: `p12`, `#intro` or `§2.1`.

`new --from` starts a document from one of the welcome screen's starters: `letter` or `meeting-notes` here, `budget` or `shared-expenses` for `grind sheet new`.

## **8.4 Any document**

```
$ grind info report.fodt
$ grind lint report.fodt
$ grind diff book-before.fods book.fods
$ grind merge book-before.fods book.fods book-anna.fods -o book.fods
$ grind convert book.fods book.ods
$ grind convert book.fods book.grind
$ grind sheet import workbook.xlsx workbook.fods
$ grind text import letter.docx letter.fodt
$ grind text export-pdf letter.docx letter.pdf
```

`grind info` tells you what a document is and what is in it. `grind lint` checks it and ends with an error when it finds one, so you can use it in a script. `grind convert` changes between the package, the flat file and the `.grind` form. The two `import` commands convert an Excel workbook or a Word document into ODF. An export needs no import first: `grind sheet export-csv` and `export-pdf` read a workbook as it is, and `grind text export-pdf` and `export-md` a Word document. What did not come across is said as a warning; with `--strict` the command fails instead and writes nothing. `grind diff` shows what changed between two versions of a document: in a spreadsheet the cells whose formula or value was edited, apart from those that only compute something else as a result; in a text document the paragraphs added, removed, moved or reworded, word by word. To have `git diff` use it, add `*.ods diff=grind`, and the same for `.fods`, `.odt` and `.fodt`, to `.gitattributes`, and run `git config diff.grind.command "grind diff --git"`.

`grind merge` puts two versions of a document together that were made from the same one, such as yours and a colleague’s. Name the version both started from, then yours, then theirs. A spreadsheet is merged cell by cell and recalculated, a text document paragraph by paragraph. Where both of you changed the same thing, the command lists both versions, writes nothing and ends with an error; run it again with `--prefer mine` or `--prefer theirs` to settle that. Rows, columns or sheets that were inserted, removed or moved in either version, sorting included, cannot be combined with other changes and count as one such case for the whole document. To have `git merge` documents this way, add `*.ods merge=grind`, and the same for `.fods`, `.odt` and `.fodt`, to `.gitattributes`, and run `git config merge.grind.driver "grind merge %O %A %B -o %A"`.

## **8.5 Spelling from the command line**

```
$ grind text spell report.fodt --suggest
$ grind settings set spelling.text de-DE
$ grind settings set spelling.spreadsheet off
```

The first command lists the misspelt words in a document, with suggestions. The settings `spelling.text` and `spelling.spreadsheet` hold the language for each kind of document, the same ones the windows use (section 8.8).

## **8.6 Grammar from the command line**

```
$ grind text grammar letter.fodt
p2+75   builtin:repeated-word   grammar   the   “the” twice
p3+8    builtin:its-it's        grammar   its   “it's”: it is   it's
$ grind text correct letter.fodt p3+8 its "it's"
$ grind text grammar letter.fodt --picky
```

Each line is where a finding starts, its rule, its kind, the text it covers, what is wrong and what it could be instead. `grind text correct` makes one change, and refuses if the text there is no longer what you named. `--picky` adds style suggestions. `grind lint` reports the built-in checker's findings too, so a script can stop on them. `grind settings set grammar.check off` turns grammar off in every window, and the setting `grammar.ignore` holds the rules that are never reported (section 8.8).

## **8.7 More commands**

Every command has `--help`. Beyond those above, these are worth knowing:

| Command | What it does |
| --- | --- |
| `grind sheet clear` | Empty a cell or a range |
| `grind sheet insert-rows`, `delete-rows`, `insert-cols`, `delete-cols` | Insert or delete rows and columns, every formula following |
| `grind sheet extend` | Continue a series, as the fill handle does |
| `grind sheet paste --transpose`, `--op` | Paste rows as columns, or add, subtract, multiply or divide |
| `grind sheet extract` | Move a number out of a formula into a named cell |
| `grind sheet height`, `grind sheet fit` | Set row heights, or fit rows and columns to their content |
| `grind sheet hide` | Hide or, with `--unhide`, show columns or rows |
| `grind sheet merge` | Merge a range, or with `--unmerge` undo it |
| `grind sheet inspect` | Say what a range or a chart is, what its numbers add up to and what can be done with it |
| `grind sheet dependencies` | List what a cell reads and what reads it, as many levels deep as you ask |
| `grind sheet checkbox` | Add a checkbox, tick it, or take it away |
| `grind sheet comment` | Put a comment on a cell, read it, or take it away |
| `grind sheet link` | Make a cell’s text a link, see where it goes, or make it plain text again |
| `grind sheet validate` | Say what may be typed into cells, list the rules, or take them away |
| `grind sheet filter` | Filter rows by their values, or by a condition such as 'C>5000' |
| `grind sheet format-table` | Format a range as a table, with an optional totals row |
| `grind sheet rule` | Add, list or remove conditional formats |
| `grind sheet data-bar` | Add, change, list or remove data bars |
| `grind sheet print-range`, `print-repeat` | Print only some ranges, and repeat rows or columns on every page |
| `grind sheet remove` | Delete a sheet |
| `grind sheet fmt` | Print a formula in its tidy form |
| `grind sheet correct`, `grind text correct` | Replace one misspelt word |
| `grind sheet chart-add`, `chart-edit`, `chart-list`, `chart-remove`, `chart-reshape`, `chart-style` | Add, change, list, remove, move and colour charts |
| `grind search` | Find some text in every document of a folder |
| `grind calc` | The scratch calculator (section 3.22) |
| `grind text insert`, `grind text delete`, `grind text move` | Add, delete and move blocks |
| `grind text split`, `grind text join` | Split a block in two, or join it with the next |
| `grind text erase` | Erase characters, keeping the blocks |
| `grind text break`, `grind text page-setup` | Start a new page; choose the paper and the margins |
| `grind text image`, `grind text alt`, `grind text resize-image`, `grind text move-image` | Insert or replace a picture, and give it alternative text, resize it or move it |
| `grind text caret` | Move a caret by lines and print where it lands |
| `grind text words` | Count words and characters |
| `grind words` | Your personal dictionary |
| `grind project` | Print any document in its plain-text form |
| `grind licences` | The third-party components grind is built from, and their licences |

For text documents there is more: `grind text contents` inserts or updates a table of contents (section 4.12), `grind text link` and `grind text name` make links and bookmarks, `grind text inspect` says what a caret or a range is and what can be done with it, `grind text notes` lists the footnotes, and `grind text export-pdf`, `preview` and `pages` print, draw and count the `pages`. `grind user-guide guide.fodt` writes this guide to a file.

## **8.8 Your settings**

Your settings hold for every document and every window, and are never written into a document. They are in one text file, `~/.config/grind/settings.kdl`, or `%APPDATA%\grind\settings.kdl` on Windows. **Preferences** shows and changes them in every window: **Ctrl+,** in the GNOME windows, **File ▸ Preferences…** on Windows, **Grind ▸ Settings…** on the Mac and `:set` in the terminal. To change the language grind speaks, choose **Languages…** (section 5.1): it is the first setting there, and it changes at the next start. On the command line, `grind settings` lists them all, with the value of each and where it comes from:

```
$ grind settings
$ grind settings set locale de-DE
$ grind settings set grammar.ignore builtin:double-space builtin:a-an
$ grind settings unset locale
```

| Setting | Variable | What it decides |
| --- | --- | --- |
| `locale` | `GRIND_LOCALE` | How new documents spell numbers, such as `de-DE`, or `none` |
| `language` | `GRIND_LANGUAGE` | The language of menus, buttons and messages, `en` or `de`, from the next start; without it, the system's |
| `document-form` | `GRIND_DOCUMENT_FORM` | What a new document is saved as when its name has no extension: `flat`, one XML file (`.fods`, `.fodt`), or `package`, the zip (`.ods`, `.odt`) |
| `identity.name` | `GRIND_IDENTITY_NAME` | The name written as an author when you ask for one |
| `identity.anonymous` | `GRIND_IDENTITY_ANONYMOUS` | Anonymous saving, `on` or `off` (section 2.8) |
| `spelling.spreadsheet` | `GRIND_SPELLING_SPREADSHEET` | The spelling language of spreadsheets: `auto`, `off`, or one such as `de-DE` |
| `spelling.text` | `GRIND_SPELLING_TEXT` | The same for text documents |
| `grammar.check` | `GRIND_GRAMMAR_CHECK` | Whether grammar is checked, `on` or `off` |
| `grammar.style` | `GRIND_GRAMMAR_STYLE` | Style suggestions, `on` or `off` |
| `grammar.ignore` | `GRIND_GRAMMAR_IGNORE` | Grammar rules never reported, separated by commas in the variable |
| `view.fit-on-open` | `GRIND_VIEW_FIT_ON_OPEN` | Whether spreadsheets open fitted to their content, `on` or `off` |

You can also edit the file yourself, and grind keeps your comments in it:

```
// What I chose for grind
locale de-DE
identity {
    name "Ada Example"
    anonymous off
}
spelling {
    spreadsheet off
}
```

A variable counts more than the file, and an option of a command, such as `--locale`, more than both. When a value cannot be read, a command stops and names the place, and a window says so and goes on without it. An anonymous setting that cannot be read counts as on.

# **9. Automating work**

## **9.1 Scripts that build documents**

A Rhai script describes a document to generate. It cannot read arbitrary files, access the network or start programs. It can read one JSON data file from its own folder, so the same script and data produce the same document.

```
$ grind build budget.rhai -o budget.fods
$ grind test budget.rhai
```

`grind build` creates the document. `grind test` runs the checks in the script and reports any failures.

Scripts are useful for documents generated repeatedly from changing data, such as monthly reports, loan schedules, grade books or letters. The `examples` folder contains working scripts.

## **9.2 A letter to each person on a list**

A script can return several documents at once. grind then writes them into a folder, one file each. The letter examples write one business letter per recipient, laid out on a DIN 5008 template, as PDF files:

```
$ grind build examples/letters/nebenkosten.rhai -o letters --as pdf
```

The template is an ordinary text document with the page, the letterhead and the paragraph styles. The script fills in the recipient, the date and the figures, and calculates the figures itself. You design the template in any word processor and save it as a flat text document (`.fodt`).

## **9.3 Checking documents automatically**

`grind lint` checks spreadsheets and text documents for issues such as formula errors, stale results, missing styles and spelling mistakes. It does not change the document. The command returns an error if it finds a problem, so it can be used in automated checks.

## **9.4 The plain-text form**

The `.grind` form writes a document as readable text. A spreadsheet becomes a list of sheets, rows and cells:

```
$ grind sheet project book.ods
```

Edit a `.grind` file in a text editor, then open it in grind. Spreadsheet cells are stored on separate lines, so version-control tools such as Git can show which cells changed. One style or format line covers at most 65,536 cells: write several for a larger area.

## **9.5 Writing scripts in an editor**

`grind init` prepares a directory for scripts and plain-text documents. It can add a starter script, data and tests, along with editor settings and snippets for VS Code. In a Git repository, it also configures `git diff` to show spreadsheet cell changes. It preserves files you have edited.

`grind lsp` provides language-server support in compatible editors, including diagnostics, formula results and completion for functions and names. `grind definitions` prints the function definitions used for script completion.

## **9.6 In containers and CI jobs**

The command line is published as two container images, for Intel and Arm computers:

| Image | What is in it | Use it to |
| --- | --- | --- |
| `ghcr.io/fwilhe2/grind` | grind and nothing else | Run grind on a folder without installing it, or copy it into an image of your own |
| `ghcr.io/fwilhe2/grind:debian` | Debian with grind, git and jq | Run the jobs of a CI system |

**On a folder.** The image works in `/work`, so mount your folder there and write the command after the image's name, without `grind`:

```
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD":/work \
    ghcr.io/fwilhe2/grind text export-pdf report.fodt report.pdf
```

`--user` makes the files it writes yours; without it they belong to root. With Podman, leave `--user` out. On Fedora and other systems with SELinux, write `/work:z`.

**In an image of your own.** Copy the program out of the image. It needs nothing else and runs on any Linux distribution, Alpine included:

```
FROM debian:stable-slim
COPY --from=ghcr.io/fwilhe2/grind /grind /usr/local/bin/grind
```

**In a CI job.** Most CI systems run a job in an image you name, and that image needs a shell, so name the Debian one. This GitLab job keeps a PDF of a document:

```
pdf:
  image: ghcr.io/fwilhe2/grind:debian
  script:
    - grind text export-pdf report.fodt report.pdf
  artifacts:
    paths: [report.pdf]
```

A job that needs another program can install it with `apt-get`. On GitHub, `uses: fwilhe2/grind@main` installs grind in a job without a container.

To convert a whole folder or repository there are samples to copy: a script, a GitHub workflow and a GitLab job. Each makes a PDF of every document, and a CSV file of every spreadsheet's first sheet. [Running grind unattended](https://github.com/fwilhe2/grind/blob/main/doc/headless.md) explains them.

**With your settings.** A container has none of your settings. Give each as a variable (section 8.8 lists them):

```
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD":/work \
    --env GRIND_LOCALE=de-DE --env GRIND_IDENTITY_ANONYMOUS=on \
    ghcr.io/fwilhe2/grind sheet new book.fods
```

Or let it read your own file, which is the same on every run:

```
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD":/work \
    --env XDG_CONFIG_HOME=/config -v "$HOME/.config/grind":/config/grind:ro \
    ghcr.io/fwilhe2/grind sheet new book.fods
```

**Which version.** Without a version you get the newest release. To stay on one, name it: `ghcr.io/fwilhe2/grind:X.Y.Z`, or `ghcr.io/fwilhe2/grind:X.Y.Z-debian`. The Debian image is built again every week with Debian's latest security updates, under the same names.

## **9.7 In a sandbox**

For a document you do not trust, or a service that works on files other people upload, every release has the `grind` command as a sandboxed component, and a script that runs it, `grind-wasi`. It needs Python and [Wasmtime](https://wasmtime.dev), version 48 or newer, downloads the rest on first use, and lets the command see only the folders you name. Here that is the folder you are in:

```
grind-wasi info book.ods
grind-wasi text export-pdf report.fodt report.pdf
```

A document outside that folder cannot be read or written, but the others inside it can, so give a document you do not trust a folder of its own. `grind serve` and `grind lsp` do not run this way. The first command takes up to a minute, and the ones after it start quickly. To stop a document that keeps grind busy, give the script `--timeout 60` (seconds) and `--memory 1024` (megabytes) before the command.

A tool that fetches WebAssembly components from a registry finds the same component at ghcr.io/fwilhe2/grind-wasi. For many documents at once there are samples to copy: one converts a folder of them, one answers uploads and one checks pull requests. [Running grind unattended](https://github.com/fwilhe2/grind/blob/main/doc/headless.md) explains them. To run the one that answers uploads on Knative, Google Cloud Run, AWS Lambda or Azure, see [Converting documents on a serverless platform](https://github.com/fwilhe2/grind/blob/main/doc/serverless.md).

# **10. Troubleshooting**

**A file does not open.** Check what the file is with `grind info` followed by the file name. Password-protected files cannot be opened. A flat file is plain text, so a damaged one can be read in a text editor. A file that ends in the middle, as after a broken download, opens with its beginning, and a message says so. Look for a whole copy before you save over it.

**A cell shows an error such as `#DIV/0!` or `#NAME?`.** Select the cell and read its formula, or let grind explain it (section 3.6). **Check the Document** (**F8**) lists every cell with an error.

**A cell shows `###`.** The column is too narrow for the number. Widen it, or double-click the line at the right of the column letter.

**Numbers look wrong.** Check the document's locale (section 3.10). `1.234` is one thousand two hundred thirty-four in German and one and a bit in English.

**Spelling underlines almost every word.** The document is being checked in one language that is not its own. Choose the right one, or **All languages** (section 5.1).

**Grammar marks something that is right.** Right-click it and choose **Ignore Rule**. To have the rule reported again, run `grind settings` to see the rules you ignored, and `grind settings set grammar.ignore` with the ones to keep ignoring, or `grind settings unset grammar.ignore` for none. Style suggestions can be turned off on their own (section 5.4).

**grind crashed, or the computer lost power, before you saved.** On Linux, on Windows and in the terminal, start grind again without a file. It offers the work you had not saved, to go on with or to discard, and opening the file itself says so too. The browser offers it on its start page under Not saved, and the Mac saves as you go. The copy is kept on this computer only and goes when you save the document or close it without saving.

**A window says that a setting was not used, or a command refuses to run because of one.** The message names the file and line, or the variable. Correct it there, or set the value again with `grind settings set`. Until then your documents are saved anonymously if the setting for that is the one that cannot be read (section 8.8).

**A document looks different in another program.** Programs can draw the same ODF slightly differently, and a font that is not installed is replaced. To share exactly how a page looks, export a PDF.

**A command fails.** Add `--help` to the command to see what it expects. `grind --help` lists all commands.

# **Appendix A: Keyboard shortcuts**

These are the shortcuts of the Linux windows. In the word processor, **Ctrl+?** shows the full list. Anything without a shortcut is in the command palette: **Ctrl+Shift+P** in both windows, or **Ctrl+K** in the spreadsheet. In the spreadsheet, **Alt+Shift** with an arrow key inserts rows or columns on that side (section 3.17).

| Keys | Spreadsheet | Text document |
| --- | --- | --- |
| Ctrl+N | New document | New document |
| Ctrl+O | Open | Open |
| Ctrl+S | Save | Save |
| Ctrl+Shift+S |  | Save as |
| Ctrl+Z | Undo | Undo |
| Ctrl+Shift+Z | Redo | Redo |
| Ctrl+F | Find | Find |
| Ctrl+G |  | Go to an address |
| Ctrl+K | Command palette | Insert a link |
| Ctrl+L, Ctrl+Shift+L |  | Bulleted list, numbered list |
| Ctrl+C, Ctrl+X, Ctrl+V | Copy, cut, paste | Copy, cut, paste |
| Ctrl+D, Ctrl+R | Fill down, fill right |  |
| Ctrl+B, Ctrl+I, Ctrl+U | Bold, italic, underline | Bold, italic, underline |
| Ctrl+0 | Reset zoom | Paragraph |
| Ctrl+1 to Ctrl+3 |  | Headings 1 to 3 |
| Ctrl+Enter |  | Start a new page |
| Ctrl+Shift+T |  | Insert a table |
| Ctrl+Shift+I |  | Insert a picture |
| Ctrl+Shift+O | Print preview (Ctrl+Shift+P on Windows) | Print preview (the outline on Windows) |
| Ctrl+Shift+U | Show the source | Show the source |
| Ctrl+Alt+S |  | Save as Markdown |
| Ctrl+Shift+E | Export as PDF (in the browser) | Export as PDF |
| Ctrl+Shift+P | Command palette | Command palette (print preview on Windows) |
| Ctrl+P | Print | Print |
| F2 | Edit the cell |  |
| F4 | Cycle the `$` markers of a reference, while typing a formula |  |
| F8 | Check the document | Check the document |
| F9 | Recalculate | Outline |
| F10 | Main menu | Main menu |
| Alt+Enter | Details | Details |
| Ctrl+; | Enter today's date (Control+; on a Mac) |  |
| Alt+↓ | Choose from the list of the cell, or a date from its calendar |  |
| Shift+F7 | Spelling on and off |  |
| Ctrl+? |  | List of shortcuts |

**In the other programs.** In the browser, **F1** lists the shortcuts. In the terminal, `]` and `[` go to the next and previous misspelt word, `}` and `{` to the next and previous grammar finding. On Windows, **F7** goes to the next misspelt word and **Ctrl+F7** to the next grammar finding; on the Mac, **Option+Cmd+;** goes to the next grammar finding.

# **Appendix B: Glossary**

**Block.** A paragraph, heading or list item in a text document.

**Bookmark.** A name for a place in a text document, which keeps pointing at the same place when you edit above it.

**Cell.** One box of a spreadsheet, named by its column and row, such as B3.

**Command palette.** The searchable list of every command, opened with Ctrl+K.

**Flat file.** An ODF document saved as one plain text file: `.fods` or `.fodt`.

**Formula.** A cell entry that starts with `=` and calculates a value.

**Fill handle.** The small square at the corner of the selected cells, dragged to continue a series.

**Name.** A word that stands for a cell or a range, such as `vat`, used in formulas instead of an address.

**Lint.** An automatic check of a document for mistakes.

**Locale.** The conventions a document follows for writing numbers, such as which character is the decimal point.

**ODF.** The OpenDocument Format, the open standard grind uses for its files.

**Scratch calculator.** A list of calculations, one a line, that can become a spreadsheet.

**Package.** An ODF document saved as a compressed archive: `.ods` or `.odt`.

**Range.** A rectangle of cells, named by two corners, such as B2:B7.

**Template.** A document that provides the page, the letterhead and the styles for other documents.
