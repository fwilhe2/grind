<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Recovery copies

A client that is killed, crashes or loses power gives its unsaved work back at the next start. While a
document has unsaved edits, a copy of it is kept in a folder of grind's own, and it goes when the
document is saved or given up. The rules are `open/src/recovery.rs`, for every client with a file
system; the browser keeps drafts in its own storage by the same ones (`ui_web/src/draft.rs`).

**It is not autosave** (`doc/not-doing.md`): the document's own file is written when somebody saves.

## The rules

- **When.** 1.5 seconds after an edit, on a thread of its own. After a copy that took long, twenty
  times as long as it took, up to a minute. The last edits are written on the way out if the process
  gets that far, which Windows allows when it shuts down.
- **Where.** `$XDG_STATE_HOME/grind/recovery` (`~/.local/state/grind/recovery`), in a folder only its
  owner opens. Never beside the document, where a synchronised folder or a repository would take it.
- **What.** The document in the form it was read in, or a package. A Markdown document is Markdown,
  so that saving still re-spells only what was edited, unless it has a new picture no file holds. In
  front of it four lines: a mark, its kind, its name and its path.
- **Whose.** Each copy has a lock file, locked by the process that writes it. The system lets go of
  it with the process, so a copy whose lock is free was left behind.
- **When it goes.** On a save, and on closing a document whose changes were discarded.
- **After a panic.** An edit that panics leaves the document's lock poisoned, and no copy is taken of
  what may be half an edit: the copy from before it stays.
- **Saving what was recovered** writes the file it came from, unless that was written since the copy
  was. Then the document is untitled, so that saving cannot undo the newer file.

## What it costs (2026-12-26, release build)

Only the clone holds up the window. The rest is on the copy's own thread.

| Cells | Clone | Written flat | Written as a package | Peak memory, one after the other |
|---|---|---|---|---|
| 200,000 | 8 ms | 0.11 s, 15 MB | 0.17 s, under 1 MB | 89 MB |
| 1,600,000 | 105 ms | 0.89 s, 123 MB | 1.3 s, 4 MB | 605 MB |

The largest document of R7 takes 3 ms. So a sheet of 1.6 million cells is copied about every
twenty to thirty seconds while it is edited.

## The clients

| Client | Offers it |
|---|---|
| Terminal | First on the welcome pane: Enter recovers, `x` discards. Opening the file itself says that there is newer work |
| GNOME, both windows | A dialog when a window starts empty: a row recovers, its button discards. A window on the file itself offers it in a toast. Each window offers its own kind |
| Browser | The start page, under *Not saved* |
| Mac | Saves in place as it goes, as its platform does |
| Windows | A dialog when a window starts empty, or on the file itself: Recover, Discard, Later. Both kinds in one list, as the window shows both |

`ui_tui/tests/recovery.rs` kills the terminal client after an edit and finds the work again, and
`recovery_tests` in each GNOME window's `main.rs` does it with a window. The windows skip it without a
display. The Windows window's drive ends the program after an edit and recovers, saves and discards what it
left (`.github/scripts/win32-drive.sh`), with every build.
