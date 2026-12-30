<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Fewer workflows, fewer Macs, and no build made only for a report

## Problem

GitHub has too few hosted Macs, and a release or a push to main waits for each one it asks for. On
2026-12-29 the Mac build of main got no runner four times in a row. Beside that, the workflows do
work nobody needs: three jobs rebuild everything to print a table, three workflows hold one short
Linux job each, and one workflow has never run.

## Proposal

One commit per step, in this order. The numbers are from the `artifacts` run 52601105368.

1. **Screenshots**: `screenshots.yml` goes. It took one more Mac after every green build of main.
2. **`cargo bloat`** goes from `artifacts.yml`: 11 of 19 minutes on Linux x86_64, 11 of 19 on
   Windows x64, 9 of 19 on Windows arm64. The sizes are measured by `sizes.py` and stay, and so
   does the list of crates linked at two versions.
3. **`gtk.yml`, `win32.yml` and `macos.yml`** become jobs of `ci.yml`. The Wine job that only a
   person starts gets a file of its own, `win32-wine.yml`. `CHECKS` in
   `.github/scripts/reruns.py` loses three names, and `runner-retry.yml`'s list too.
4. **`mac-session.yml`** goes: never run, wants three secrets, opens a machine to a network.
   `scripts/mac-remote.sh` loses its `session` verb. `mac-drive.yml` stays.
5. **Two Macs a release instead of three**: `release.yml`'s `binaries` job builds both Mac targets
   of `grind` and `grind-tui` on one runner. By itself, and only after a dry run, because it
   changes how shipped files are built.

Not touched: the weekly reports (`fuzz`, `mutants`, `coverage`, `proofs`), which hold nothing up.

## Status

Nothing of this is pushed before `v0.11.2` is tagged: the release running since 2026-12-30 08:25
UTC (run 52711566030) goes on with whatever is newest on main, and would wait for a new round of
checks. The release adds two commits to main, so `git pull --rebase` comes before the push. The
commit `9163137d` (a release starts missing checks itself) waits for the same push.

Steps 1 to 4 are committed on main. Step 5 is committed on the local branch `two-macs-a-release`,
by itself so that no release uses it before its dry run. Neither is pushed.

To go on after an interruption: `git log origin/main..` shows which steps are committed, the boxes
below say which are done, and `git status` shows the one in progress.

## To do

- [x] 1. Screenshots
- [x] 2. `cargo bloat`
- [x] 3. `gtk`, `win32` and `macos` into `ci`
- [x] 4. `mac-session.yml`
- [ ] Pushed after `v0.11.2` is tagged, and every check on main green
- [ ] 5. Two Macs a release: written
- [ ] 5. Two Macs a release: a dry run went through, both Mac archives checked
