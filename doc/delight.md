<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Delight

Twenty small things that make grind pleasant to use rather than merely correct. Each sits inside
the product line (`doc/not-doing.md`), each is one commit with its tests, and a decision two
shells would hold goes into the core first (`doc/simplicity.md`). The list is in the order it is
being built; *Status* says what landed.

## 1. Feedback

| # | Item | What it means | Status |
|---|---|---|---|
| 1 | **Undo shows what it did** | After an undo or a redo the cells or paragraphs it touched light up briefly and fade, so a large undo is seen rather than trusted. The core names the place (`Action::footprint`); a shell only times the fade. | Built in every window; the terminal marks until the next key. |
| 2 | **Undo says what it will undo** | *Undo Typing in B4*, *Undo Formatting of A1:C3*, *Redo Insert Rows 4–6*, read off the history entry itself: no edit has to remember a label. | Built: menus and tooltips in every window, the terminal's status line, `grind info`. A merge is named by its anchor cell. |
| 3 | **An undo button on a destructive edit** | Deleting rows or columns, sorting, Normalize Number Locale and Fit say what they did in a passing message that carries *Undo*. | Built: the core names it (`App::undo_offer`); a button in the GNOME, browser and Mac windows, the key on the Windows banner and the terminal's status line. |
| 4 | **The selection summary is a button** | A click on *Sum 1,234* copies the number; its menu inserts the formula below the selection. | Built: `inspect::copied` and `inspect::insert_below` in the core; a split button in GNOME, a button with a menu on the Mac, click and right-click on Windows and in the browser, `:total` and `:sum-below` in the terminal. |
| 5 | **A window remembers itself** | Size, the Details pane and the zoom of each document, kept where the platform keeps such things. | Built in the GNOME, Windows and Mac windows (`grind_core::recall_window`); the browser and the terminal have no window size or Details pane of their own. |

## 2. The spreadsheet

| # | Item | What it means | Status |
|---|---|---|---|
| 6 | **Fill handle and Paste Special everywhere** | The GNOME window's fill handle (drag, double-click) and Paste Special in every window, over `App::extend`, `nav::fill_down_to` and `App::paste_operation`. | Built: a fill handle in every window (`:extend` in the terminal), Paste Special transposed and with arithmetic in every window (`:put-transposed`, `:put-add` and the rest in the terminal). |
| 7 | **Drag a sheet tab to reorder** | `doc/not-doing.md` §2's gate is met: every window has a tab strip. One action, one undo step. | Built: `App::move_sheet` and `grind sheet move`; a dragged tab in GNOME, Windows and the browser, a dragged sidebar row on the Mac, `:sheet-move` in the terminal. |
| 8 | **Keep the header in view** | Scrolling a sheet whose first row reads as headings past it offers, once, to freeze that row. | Built: the core recognizes heading rows; every window offers *Freeze Row 1* once per sheet, and the terminal offers `:freeze 1`. |
| 9 | **Typing completes from the column** | Typing text into a cell offers the rest of a matching entry already in the column. | Built in every spreadsheet window: the matching entry appears under the editor; Tab accepts it. The shared core chooses the nearest match in that column, preferring one above the active row. |
| 10 | **An error says why** | A selected error cell explains itself on the status line (*B4 is text: "n/a"*) and jumps to the cell that caused it, from the formula workbench's own evaluation. | Built: `place::error_cause` in the core names a referenced text cell; a status-bar button that goes there in GNOME and the browser, a click on the status bar on Windows and the Mac, `:cause` in the terminal. |
| 11 | **Dark mode tones fills down** | A document's light fills are drawn darker in a dark window, for display only: nothing written changes. | Built in GTK, Windows, Mac and browser through one core transform; the terminal keeps its user's terminal colours. |

## 3. The word processor

| # | Item | What it means | Status |
|---|---|---|---|
| 12 | **Typography as you type** | Quotes in the paragraph's language (`"…"`, `„…“`, `«…»`), `--` to an en dash, `...` to an ellipsis; one undo takes the replacement back. | Built in the core's typing (`App::type_markdown`), so in every window, the terminal and `grind text type --markdown`; the language is the paragraph style's, then the document's. |
| 13 | **Markdown as you type** | `# ` makes a heading, `- ` and `1. ` a list item, `**word**` bold — the rules of the Markdown import grind already has. | Built except `1. `: headings, `- ` lists, bold, italic, underline, strike, code, fences and links, in the core's typing. Numbered lists are `issues/numbered-lists.md`. |
| 14 | **Move a section from the outline** | Dragging a heading in the outline moves it with everything under it. | Built: `App::move_section` and `App::move_section_by` in the core; a drag in the GNOME outline and the Mac sidebar, Move Up and Move Down in the Windows Outline dialog, Move section up and down in the browser's palette, `J` and `K` in the terminal's `:outline`. |
| 15 | **Word count on the status line** | Words in the document and in the selection, and a reading time. | Built: `App::counts_between` counts a selection in the core; the status line in GNOME, Windows, the browser and the terminal, and the Mac window's subtitle, say *12 words selected* beside the document's words and reading time. |
| 16 | **Focus mode** | The chrome goes and the line being typed stays near the middle of the window. | Built: `grind_core::layout::centre` places the line; F11 or the main menu in GNOME, F11 or View ▸ Focus Mode on Windows, View ▸ Focus Mode (⌥⌘F) on the Mac, the palette's *Focus mode* in the browser (Esc leaves full screen and it), `:focus` in the terminal, which keeps its status line for commands. |

## 4. Everywhere

| # | Item | What it means | Status |
|---|---|---|---|
| 17 | **Drop a file on a window** | A dropped `.ods`, `.odt`, `.csv`, `.xlsx`, `.docx` or `.md` opens or imports; a picture dropped into text is inserted. | Built: `grind_open::dropped` decides and `grind_open::refusal` says why not; both GNOME windows, Windows, the Mac (a document opens in a window of its own) and the browser. A terminal has no drop to receive. |
| 18 | **Paste tables between programs** | An HTML table on the clipboard pastes as cells or as a text table, and cells pasted into a text document become a table. | Built: `grind_core::table_from_html` and `table_to_html`; a sheet's copy puts an HTML table of what its cells show beside the tabs, and a paste takes the tabs first, then a table (`clip::pasted`); a text paste makes an HTML table a table beside the caret's block (`Editor::paste_rich`), and a selection across cells copies as one (`Editor::selected_html`). Both GNOME windows, the browser, Windows (`HTML Format`) and the Mac; `sheet paste` and `text table --cells` read one. A terminal's clipboard is text alone. |
| 19 | **Templates on the welcome screen** | Everyday starters as cards: one click to a new document from one. | Built: `grind_open::STARTERS` (`open/starters/`) — a monthly budget, shared expenses, a letter, meeting notes — each a flat document with its formulas calculated (`Starter::document`). Cards two to a row on the welcome screens of the browser, Windows and the Mac, and on the terminal's on a letter of each title; File ▸ New from Starter on Windows and the Mac, palette rows in the browser, and a *New from Starter* submenu in each GNOME window's menu for its own kind. |
| 20 | **The palette learns** | Commands used lately come first, each shown with its key. | Built: `grind_core::search::Lately`, the last five commands each program ran, kept with its window state. The GNOME spreadsheet's palette and the browser's lead with them before anything is typed; the terminal's `:` line brings them back with ↑ and ↓. Each row already showed its key. Windows, the Mac and the GNOME word processor have menus, not a palette. |
