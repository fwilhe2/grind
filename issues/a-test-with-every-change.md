<!--
SPDX-FileCopyrightText: 2027 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Every feature and every fix comes with a test, and a check asks for it

## Problem

Most changes brought a test, and until 2027-01-01 nothing said they had to: neither `CLAUDE.md` nor `CONTRIBUTING.md` had
the rule, and no check looked. Of the 388 commits between 2026-11-28 and 2026-12-30 that changed code and added a line to
`CHANGELOG.md`, 48 touched no test. Nearly all of those are window code: dragging a sheet tab (`138bc8b6`, `2b0bf4b9`), a Save button
(`58875485`), Paste Special on Windows and the Mac (`48346f72`, `ad8a5d72`). What such a commit built can break again
without anyone noticing.

The reports that exist look backwards: `coverage.yml` and `mutants.yml` run weekly, never fail anything, and leave the
shells out of mutation altogether.

## Proposal

**The rule**: a commit that adds a feature or fixes a bug has a test that fails without it. For a fix, the test is the
bug as it was reported.

**Which test**, the cheapest that would notice:

| What changed | The test |
|---|---|
| A decision: the core, an import filter, the portable half of a shell | A unit test, or one in the crate's `tests/` |
| What a file holds | A round trip, loop C where LibreOffice reads it |
| A CLI verb | `cli/tests/cli.rs` |
| What a window does | A drive script (`ui_win32/drive/`, the Mac's `--drive`), `ui_web/smoke.sh` in the browser |
| What a window draws | A rendered frame (`--render-to`) with something asserted about it, not a golden picture |
| Logic that only a window test could reach | The logic moves into the core first (`doc/simplicity.md`), and is tested there |

**The check**: a script, `scripts/has-test.py [BASE]`, goes over the commits since `BASE`. One that adds a line under
`## Unreleased` and changes code must touch a test, or say why not in a line of its message:

```
No-Test: the button's icon only
```

Decisions:

- **A release note is what makes a commit ask for a test.** Every change someone would notice has one already
  (`CLAUDE.md`, Conventions), and refactors, documentation and CI have none, so nothing has to be classified again.
- **It fails**, in CI's push checks and when run by hand before a push. A report would be the third one to read.
- **The reason is free text and is not judged.** It stands in the history, where it can be counted.
- **Commit by commit, not per push**: main takes commits directly, and each should stand by itself.
- **Only commits after the check lands.** The 48 are not made up for here.

## To do

- [x] `scripts/has-test.py`: what counts as a test is a path (`tests/`, `*.drive`, `smoke*.js`, `*-test.py`) or an added
      `#[test]`, `#[gtk::test]`, `proptest!` or assertion line. Tried over the commits above: it names 50 of 389, nearly
      all window code. Lists that a change has to update anyway (`commands.txt`, `parity.rs`) do not count.
- [x] Its own test, `scripts/has-test-test.py`, as `scripts/release-notes-test.py` is for the release notes.
- [x] `has-test.yml` over the pushed commits. Not a step in `ci.yml`, where a run still waiting is dropped when the next
      push comes, and its commits would never be looked at. Bots' commits pass without a line.
- [x] The rule and the table in `CONTRIBUTING.md`, the rule and the command in `CLAUDE.md`, *Conventions*.
- [x] `.claude/skills/prepare-release` lists the `No-Test:` lines since the last release.
- [ ] After a month (from 2027-02-01): how many commits carry `No-Test:`, and were the reasons good? If most are windows, the drives
      are what is missing, not the rule.

## Caveats

- **A test touched is not a test that would notice.** The check cannot tell; `scripts/mutants.sh` can, on the library
  crates, and stays a report.
- **A red check comes after the push**, since main takes commits directly. So the script has to be quick enough to run
  before one, and a forgotten line is answered with the test in the next commit.
- **GNOME's windows have no drive** (`issues/gnome-windows-play-scripts.md`), so until then more of their commits will
  say `No-Test:`.
- **Out of scope**: the gaps in code that is there already (`issues/tests-for-what-is-new.md`), and a coverage
  percentage, which is not a target here.
- **No line in `CHANGELOG.md` or the user guide**: this is for working on grind.
