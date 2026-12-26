<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The Windows window is driven by a test before it ships

## Problem

`ui_win32/src/win.rs` is the largest hand-written source file in the repository: 11,263 lines, 303
top-level functions, and no test. CI type-checks and lints it, runs the portable half's tests, and
renders frames with `--render-to`, which opens no window. Nothing in CI sends the window a message:
`.github/workflows/artifacts.yml` says why (a message box on a headless runner waits forever).

Driving it is known to find what the rest does not. `doc/windows-shell.md` on Wine: it found "a hard
crash that `cargo check`, clippy and 104 unit tests all passed clean". That was done by hand, and
nobody has to do it before a release.

**One class of fault is silent.** The window's state is borrowed for a call, and Windows can send the
window another message during it. `borrow_pane` (`win.rs:1841`) then answers `None`. A debug build
panics; a release build carries on as if there were no document. Of the 351 callers, one that has
nothing to return does not notice. `EN_KILLFOCUS` is one such message, and it is what commits a
cell's text (`win.rs:2108`), so an edit could be lost without a word. That consequence is read from
the code, not reproduced.

## Proposal

The Mac shell has the answer: `ui_mac/src/drive.rs` runs a script of clicks and keys inside the real
window, and `mac-drive.yml` runs it on published binaries. Windows gets the same.

Decisions:

- **Where it runs.** Recommended: on the Windows runner that built the binary, as a later step of
  the same job. `doc/windows-shell.md` decided against Wine in CI, since a green Wine run is no
  evidence about Windows, and that stands.
- **How dialogs behave under a script.** As with `--render-to`, a script means nobody is watching:
  messages go to stderr and fail the run instead of waiting.
- **What a re-entered message does in a release build.** Recommended: it is counted, the drive fails
  when the count is not zero, and one that carries an edit is posted again rather than dropped.
- **`win.rs` is split along the way**, not first. `doc/simplicity.md` phase 6 already names it. The
  drive is what makes a split safe to do, together with byte-identical frames.

## To do

- [ ] Read `ui_mac/src/drive.rs`: which part of the script language is portable. It moves where both
      shells can use it.
- [ ] Windows: `--drive SCRIPT`, dialogs answered or refused, a non-zero exit on failure.
- [ ] A script that types in a cell and leaves by click, Tab and the name box, saves, and compares
      the file; one that opens each menu; one for a text document.
- [ ] `artifacts.yml` runs it on x64 and arm64, with a time limit.
- [ ] Count re-entered messages, and look for a way to drop an edit with one. Fix it if there is one.
- [ ] `win.rs` split: one pane or dialog per commit.
- [ ] `doc/windows-shell.md`; `CHANGELOG.md` if a fault was fixed.
- [ ] Then the recovery copy, which waited for this (decided 2026-12-26): `grind_open::Keeper`, wired as
      in the GNOME windows (`doc/recovery.md`), and its rows in `doc/feature-matrix.md` and the user
      guide.

## Caveats

- Window tests can fail for reasons that are not ours. A drive that fails now and then is worse than
  none: it stays out of what blocks a release until it has run clean for a month.
