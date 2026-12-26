<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A crash does not lose unsaved work in the GNOME and terminal clients

## Problem

If grind stops unexpectedly, everything since the last save is gone in four of the six clients: both
GNOME windows, the Windows window and the terminal.

- The Mac saves in place as it goes (`ui_mac/src/document.rs`).
- The browser keeps a draft in `localStorage` while a document is edited and offers it again
  (`ui_web/src/draft.rs`).
- The other four have nothing. The terminal's panic hook puts the screen back and saves nothing
  (`ui_tui/src/main.rs:392`).

A panic is one way to get there, next to a power cut, a killed session or running out of memory. The
code is careful about panics, and still:

- `=INDIRECT("R[9223372036854775807]C1";0)` panics a debug build
  (`sheet/src/formula/eval.rs:1209`); release builds wrap the addition instead.
- Both `App`s call `.unwrap()` on every lock. After a panic inside an edit the lock is poisoned, and
  saving panics too (tried on 2026-12-25 against `grind_sheet::App`). So a shell that caught the
  panic could still not save the document.
- No shipped code catches a panic. In a window callback one most likely ends the process, because it
  cannot unwind through the C caller; this was not tried in each shell.

## Proposal

**Decided 2026-12-26:** yes, for the two GNOME windows and the terminal. Windows is left out until
its window is tested in CI (`windows-window-tested-in-ci.md`).

These three clients keep a recovery copy beside grind's own settings, never beside the document, and
offer it at the next start.

This is not what `doc/not-doing.md` rules out. It keeps **autosave** to the Mac: a GNOME,
Windows or terminal user expects a save when they ask for one. A recovery copy leaves the document
alone, so it is not that autosave, and the browser's drafts already are this feature.

Decisions:

- **Where the browser's rules hold.** `ui_web/src/draft.rs` has answered when to write (a pause
  after an edit, longer when writing is slow), when to drop a copy (saved, or let go of) and how to
  offer it. Those rules move into a crate these clients can use (`doc/simplicity.md` rule 2).
- **What it keeps of a document that is private.** A copy holds the document's contents in a second
  place. It is readable by its owner only, goes when the document is saved or closed, and a setting
  turns it off only if somebody needs that (rule 3).
- **What happens to a poisoned lock.** `grind serve` takes the state anyway
  (`PoisonError::into_inner`). For a document that means saving what may be half an edit, so
  recommended: only the recovery copy of the state *before* the edit is offered.

## To do

- [x] Decide.
- [x] `doc/not-doing.md`: its autosave row says that a recovery copy is something else.
- [x] Measure what a copy costs: time to write the largest R7 document, and the 1.6-million-cell
      workbook of `doc/feature-matrix.md`, off the window's thread.
- [x] The rules in one place, tested without a window: when to write, when to drop, what to offer.
- [x] The terminal (`doc/recovery.md`, `ui_tui/tests/recovery.rs`).
- [ ] The two GNOME windows.
- [ ] A test of a GNOME window killed after an edit, which finds the work again.
- [ ] GNOME in `doc/feature-matrix.md`, the user guide, `CHANGELOG.md`.

## Caveats

- An imported workbook is untitled until it is saved; its copy needs a name that says where it came
  from.
- `core/tests/generic.rs` (R8) and `cli/tests/local_only.rs` (R12) still have to pass: a recovery
  copy stays on this computer.
