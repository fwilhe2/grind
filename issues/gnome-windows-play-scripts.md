<!--
SPDX-FileCopyrightText: 2027 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The GNOME windows play the scripts the Windows and Mac windows do

## Problem

`grind-win32` and `grind-mac` take `--drive SCRIPT --out DIR`: keys, clicks and menu items played into the real window,
in one language (`ui_mac/src/script.rs`), and CI runs them (`doc/windows-shell.md`, *The drive*). The GNOME windows
have no such thing. What CI sees of them is `--render-to`, a frame nobody touched, and
`.github/scripts/gtk-a11y.py`, which presses a few keys to ask what a screen reader finds. So most changes to those
windows land with no test: 20 of the 48 commits with a release note and no test between 2026-11-28 and 2026-12-30
touched `ui_sheet_gtk` or `ui_text_gtk`.

## Proposal

`--drive` in both GNOME shells, reading the same language.

- **Decision: how keys and clicks get in.** From inside the process, as on Windows and the Mac, or from outside as the X
  server's test input, which `gtk-a11y.py` already does under Xvfb. The second goes through GTK's own event handling
  and needs no code in the shells for input, but runs only under X; to be tried first.
- **Decision: menus by their English titles**, as the other two have them, through the actions behind them.
- **Decision: where `script.rs` lives.** Three shells read it then, so it moves out of `ui_mac`.

## To do

- [ ] The first decision, by playing `ui_win32/drive/sheet.drive` both ways into the spreadsheet.
- [ ] `script.rs` in a place all three shells take it from.
- [ ] `--drive` and `--out` in `grind-sheet-gtk` and `grind-text-gtk`, failing for what a run on Windows fails for.
- [ ] The scripts of `ui_win32/drive/` shared as far as the three windows have the same menus, and the saved document
      checked as `win32-drive.sh` does.
- [ ] A step in `ci.yml` beside `gtk-a11y.py`, a warning only until it has run clean for a month.
- [ ] `doc/sheet-shell.md` and `doc/text-shell.md`.

## Caveats

- A drive that fails now and then is worse than none (`issues/windows-window-tested-in-ci.md`).
- **Out of scope**: the browser, which has `ui_web/smoke.sh`, and the terminal.
- **No line in `CHANGELOG.md` or the user guide**: `--drive` is not a user feature.
