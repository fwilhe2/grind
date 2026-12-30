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
5. **One Mac a release instead of three**: `artifacts.yml`'s `macos` job, which builds the app,
   also builds `grind` and `grind-tui` for both Macs when a release calls it, and `release.yml`'s
   `attach` job attaches them. By itself, and only after a dry run, because it changes how shipped
   files are built. Over 62 tries up to 2026-12-30, a hosted Mac did not come in 37.

Not touched: the weekly reports (`fuzz`, `mutants`, `coverage`, `proofs`), which hold nothing up.

## Status

0.11.2 is tagged. All five steps are on main since 2026-12-30. The dry run of step 5 (run
52731646474) failed in "The command lines a release attaches": `--bin grind-tui` names no default
package. It names the packages now, and needs a new dry run before the next release.

To go on after an interruption: `git log origin/main..` shows which steps are committed, the boxes
below say which are done, and `git status` shows the one in progress.

## To do

- [x] 1. Screenshots
- [x] 2. `cargo bloat`
- [x] 3. `gtk`, `win32` and `macos` into `ci`
- [x] 4. `mac-session.yml`
- [x] Pushed after `v0.11.2` is tagged, and every check on main green
- [x] 5. One Mac a release: written, on the branch `one-mac-a-release`
- [x] 5. One Mac a release: merged into main
- [ ] 5. One Mac a release: a dry run went through: `gh workflow run release.yml -f dry_run=true`.
      A dry run does not attach, so look into its `grind-cli-macos` artifact too.
