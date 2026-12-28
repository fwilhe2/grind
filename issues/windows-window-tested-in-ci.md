<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The Windows window is driven by a test before it ships

## Problem

`ui_win32/src/win.rs` is the largest hand-written source file in the repository: over 11,000 lines,
303 top-level functions, and no unit test. Since 2026-12-28 a script is played into the window in CI
(`doc/windows-shell.md`, *The drive*), which is what makes splitting the file safe, and adding the
recovery copy, the one thing the GNOME windows keep that this one does not.

## Proposal

The Mac shell has the answer: `ui_mac/src/drive.rs` runs a script of clicks and keys inside the real
window, and `mac-drive.yml` runs it on published binaries. Windows has the same.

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

- [x] The script language is `ui_mac/src/script.rs`, read by both shells.
- [x] Windows: `--drive SCRIPT`, what a box would say refused, a non-zero exit on failure.
- [x] Scripts for a cell left by click, Tab and the name box, for each menu, and for a text document
      (`ui_win32/drive/`). They found three faults, all fixed: Ctrl+S ignored during an edit, a saved
      document still marked as changed, and the caret after a redo.
- [x] `artifacts.yml` runs it on x64 and arm64, with a time limit.
- [x] Re-entered messages are counted. No call made while the state is borrowed takes the keyboard
      from the cell, so no way to drop an edit was found; one that came anyway is posted again.
- [ ] After a month of clean runs (from 2027-01-28): take `continue-on-error` off the drive's step in
      `artifacts.yml`.
- [ ] `win.rs` split: one pane or dialog per commit.
- [x] `doc/windows-shell.md` (*The drive*); `CHANGELOG.md`.
- [ ] Then the recovery copy, which waited for this (decided 2026-12-26): `grind_open::Keeper`, wired as
      in the GNOME windows (`doc/recovery.md`), and its rows in `doc/feature-matrix.md` and the user
      guide.

## Caveats

- Window tests can fail for reasons that are not ours. A drive that fails now and then is worse than
  none: it stays out of what blocks a release until it has run clean for a month.
