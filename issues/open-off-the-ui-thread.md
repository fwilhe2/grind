<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Opening a large document never freezes a window

## Problem

Opening a large workbook takes time: one of 1.6 million styled cells takes about a minute
(`doc/feature-matrix.md`, gap 2). Only the two GNOME windows do that work off their UI thread.
The spreadsheet's reads on a worker (`Ui::load_then`), shows a toast, defers recalculation
(`App::defer_recalc`) and pays it on a worker under a read lock, with its actions off.

Every other client reads, imports and recalculates on its UI thread: Windows, the Mac, the
terminal and the browser. While it works, the window does not redraw, does
not answer, and on Windows and the Mac is marked as not responding. A large `.docx` import has the
same problem in the text windows. The shared half, `App::open_document`, exists
(`sheet/src/lib.rs`).

## Proposal

Every client opens and recalculates the way the GNOME spreadsheet window does.

Decisions:

- **The work is the core's, the waiting is the shell's.** Reading, importing and the first
  recalculation run on a worker with no `App` and no widget (`grind_open`, then
  `App::open_document`), as `Ui::load_then` does. A shell only starts the worker, shows that it is
  opening, and refuses a second open meanwhile.
- **What the window shows while it waits** is each platform's own (`doc/native-chrome.md` §1): a
  toast on GNOME, the status bar and a busy cursor on Windows, the document window's progress on
  the Mac, the status line in the terminal, a banner in the browser.
- **The browser needs a Worker.** wasm on the page's thread cannot be moved; the core runs in a
  Web Worker with the bytes passed in and the document passed back. That is the largest part, and
  may be its own issue.
- **Cancel** is offered where the platform's apps offer it; a cancelled open leaves the window as it
  was.
- **A threshold, not always.** A small document opens as now, so nothing flickers. The worker is
  used for everything; the *opening…* state shows only past a short delay.

## To do

- [ ] (The Word document's steps are measured: `doc/feature-matrix.md`, gap 2.) Measure each client opening the 1.6-million-cell workbook and a large `.docx`; write the
      numbers in `doc/feature-matrix.md`.
- [ ] Core: anything `Ui::load_then` does that another shell would repeat moves into
      `grind_open` or the app crates. For text it is there: a worker opens a document in an `App`
      of its own and sets its pages (`grind_print::session::Prepared`); the window takes both over
      (`App::take_over`, `Session::adopt`). The spreadsheet's read and import are still the GNOME
      window's own.
- [x] GNOME text window (`Ui::load`), a file handed to a running window included. At start-up the
      file is read and its pages set before there is a window, so none stands there frozen.
- [ ] Windows: a worker thread, a message back to the window, the status bar.
- [ ] Mac: off the main thread, back on it with the document.
- [ ] Terminal: a worker, the status line, keys refused meanwhile except quit.
- [ ] Browser: a Web Worker for open and import; `ui_web/smoke.sh` opens a large file and the page
      answers while it does.
- [ ] Recalculation after an edit that takes long: the same treatment, where a client has it.
- [ ] `doc/feature-matrix.md` gap 2 closed; `CHANGELOG.md`.

## Caveats

- **Not faster opening.** This keeps windows responsive; making the read itself faster is a
  separate measurement (`doc/craft-corpus.md` has the import timings).
- **Saving a large document** blocks too; it is shorter, and is left for when someone reports it.
- **The browser Worker** changes how the page holds its `App`; if it grows, it gets its own issue.
