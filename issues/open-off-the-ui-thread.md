<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Opening a large document never freezes a window

## Problem

Opening a large workbook takes time: one of 1.6 million styled cells takes about a minute
(`doc/feature-matrix.md`, gap 2). The two GNOME windows and the terminal do that work off their UI thread, and Windows and the Mac
the opening. The GNOME spreadsheet reads on a worker (`Ui::load_then`), shows a toast, defers
recalculation (`App::defer_recalc`) and pays it on a worker under a read lock, with its actions off.

The browser sets a text document's pages on it. While it works, the page does not redraw and does not answer. The shared half is `grind_open::open` (`open/src/lib.rs`).

## Proposal

Every client opens and recalculates the way the GNOME spreadsheet window does.

Decisions:

- **The work is the core's, the waiting is the shell's.** Reading, importing and the first
  recalculation run on a worker with no `App` and no widget (`grind_open::open`, then
  `App::open_document`), as `Ui::load_then` does. A shell only starts the worker, shows that it is
  opening, and refuses a second open meanwhile.
- **What the window shows while it waits** is each platform's own (`doc/native-chrome.md` §1): a
  toast on GNOME, a dialog with Cancel on Windows, a small window with Cancel on
  the Mac, the status line in the terminal, a dialog with Cancel in the browser.
- **The browser needs a Worker** for imports, which sends ODF back: it shares no memory with the page,
  so a document cannot be passed. The page reads that ODF in turns (`doc/web-shell.md`, "Opening a
  large file"), and recalculates from a copy of the document, in turns as well.
- **Cancel** is offered where the platform's apps offer it; a cancelled open leaves the window as it
  was.
- **A threshold, not always.** A small document opens as now, so nothing flickers. The worker is
  used for everything; the *opening…* state shows only past a short delay.

## To do

- [ ] (The Word document's steps are measured: `doc/feature-matrix.md`, gap 2.) Measure each client opening the 1.6-million-cell workbook and a large `.docx`; write the
      numbers in `doc/feature-matrix.md`.
- [x] Core: `grind_open::open` reads, imports and parses a file of either kind with no window. A
      spreadsheet is then held by `App::open_document`; a text document's pages are set on the
      worker too (`grind_print::session::Prepared`), and the window takes both over
      (`App::take_over`, `Session::adopt`).
- [x] GNOME text window (`Ui::load`), a file handed to a running window included. At start-up the
      file is read and its pages set before there is a window, so none stands there frozen.
- [x] Windows (`ui_win32/src/opening.rs`): a worker thread, and after a moment a dialog over the window whose
      Cancel gives the open up. Checked for Windows and the worker tested; nobody has seen the dialog there yet.
      A file named on the command line is still read before there is a window.
- [x] Mac (`ui_mac/src/opening.rs`): a worker under AppKit's own open, and after a moment a window with Cancel;
      `mac-frames.sh` opens a large file and times how long the windows go without an answer.
- [x] Terminal (`ui_tui/src/opening.rs`): a worker, the status line, keys refused meanwhile except
      Esc and Ctrl+C, which go back to the document that was open.
- [x] Browser (`ui_web/src/opening.rs`): a Web Worker for imports, spreadsheets read in turns, a dialog with
      Cancel; `ui_web/smoke.sh` opens a large file and the page answers while it does.
- [ ] Browser: a text document's pages set in turns too; the print module does it in one go, about 0.5 s for
      46 pages.
- [x] Terminal: recalculation on a worker (`open/src/recalculating.rs`), keys kept until it is done.
- [x] Windows (`ui_win32/src/recalculating.rs`): the same worker, the status bar, and what is typed and clicked held
      until it is done; `win32-drive.sh` types during one and times how long the window goes without an answer.
- [x] Mac (`ui_mac/src/recalculating.rs`): the same worker, the title bar's second line, and events put back on the
      queue afterwards; `mac-frames.sh` types during one and times how long the windows go without an answer.
- [x] Browser (`ui_web/src/sheet/recalculating.rs`): recalculation in turns, the message line, and what is typed
      entered afterwards; `ui_web/smoke-static.js` types during one and times how long the page goes without an answer.
- [ ] Mac: the sidebar's Problems on a worker. `Places::rows` (`ui_mac/src/sidebar.rs`) runs `App::lint` over the whole
      document on the UI thread once edits pause, and its stale-value rule calculates every formula: about 440 ms of
      no answer on `ui_win32/drive/recalc.fods` (macOS 15 runner, 2026-12-29). GNOME lints on a worker already. Then
      lower the 500 ms limit of `mac-frames.sh`'s "a long recalculation".
- [ ] `doc/feature-matrix.md` gap 2 closed; `CHANGELOG.md`.

## Caveats

- **Not faster opening.** This keeps windows responsive; making the read itself faster is a
  separate measurement (`doc/craft-corpus.md` has the import timings).
- **Saving a large document** blocks too; it is shorter, and is left for when someone reports it.
