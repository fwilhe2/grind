<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A release takes its version from the changelog

## Problem

A release is started with a `bump` input of patch, minor or major (`.github/workflows/release.yml`,
`workflow_dispatch`). The workflow hands it to `fwilhe2/bump-version` to bump the latest tag.
Whoever starts the run chooses the version, so nothing ties it to what changed: a release with a
breaking change can go out as a patch.

The information to decide it is already there. `CHANGELOG.md`'s `## Unreleased` has three fixed
headings, *Breaking changes*, *Changes* and *Fixes* (`scripts/release-notes.py`, `TEMPLATE`).
Every change someone using grind would notice adds a line under one of them in the same commit
(`CLAUDE.md`, Conventions). What decides the heading is the judgement of whoever wrote the line,
with nothing to check it against.

## Proposal

The version follows semantic versioning, computed from the Unreleased section. The `bump` input
is removed, so `dry_run` is the workflow's only input.

Decisions:

- **The rule from 1.0.** Against the latest release tag: any line under *Breaking changes* makes
  a major release; else any line under *Changes* a minor one; else a patch. An Unreleased section
  with no lines is a patch, released with "No changes a user would notice.", as `notes` already
  writes it.
- **The rule before 1.0.** Semver gives 0.x no meaning, so the usual convention: *Breaking
  changes* raise the minor version, everything else the patch.
- **Main's version is a floor.** The release is the higher of the computed version and main's own
  version without `-dev`. Going to 1.0 is then one deliberate commit setting main to `1.0.0-dev`
  with `scripts/set-version.sh`, made once `doc/stability.md` exists
  (`issues/what-1-0-promises.md`). It is the one named exception to "only the release workflow
  runs `set-version.sh`" (`CLAUDE.md`, Releases), and it needs no input on the workflow.
- **One place computes it.** `scripts/release-notes.py next` reads the section and the latest
  tag and prints the version. The workflow's *The release version* step calls it, and
  `fwilhe2/bump-version` leaves the workflow. The first release's rule (main's version, with
  nothing to bump) is the floor rule with no tag.
- **Every run says why.** The job summary shows the computed version and the lines that decided
  it, in a dry run too, so a wrong heading is caught before anything is pushed.
- **Breaking is defined, not felt.** A change is breaking when it breaks a surface
  `doc/stability.md` lists as kept. Until that document exists, the list in
  `issues/what-1-0-promises.md` is the guide.
- **Claude classifies every line critically.** `CLAUDE.md`'s changelog convention gains the
  questions to ask of each change before choosing its heading: did it remove or rename a verb, a
  flag, a JSON field, a setting or a generator function? Does a file, a command or a script that
  worked before now fail or give a different result? Is the fix a behaviour change someone may
  have relied on? When in doubt, the change is breaking and says what to do instead. The
  `prepare-release` skill re-checks every line's heading against the same questions before a
  release.

## To do

- [x] `scripts/release-notes.py next`: the version from the section, the latest tag and main's
      version; the reasons printed for the summary; tests for each heading, an empty section,
      the 0.x rule, the floor and no tag at all, run in CI.
- [x] `release.yml`: remove `bump` and `fwilhe2/bump-version`; *The release version* calls
      `next`; the job summary; its header comment (step 2).
- [ ] A dry run of the Release workflow after the change: the summary shows the version and the
      lines that decided it.
- [x] `CLAUDE.md`: Releases (no bump, the floor, the 1.0 exception to `set-version.sh`); the
      changelog convention's questions.
- [x] `.claude/skills/prepare-release/SKILL.md`: re-check every line's heading, and report the
      version the release will compute.
- [x] `issues/what-1-0-promises.md`: its release-notes box points here (a7cc56d2).

## Caveats

- **The version is only as right as the headings.** A breaking change filed under *Changes*
  releases a minor version. The questions, the skill's re-check and the dry run's summary are the
  safeguards; nothing can check a heading mechanically.
- **Nothing un-releases.** A wrong version that went out is corrected by the next release, not by
  moving a tag.
- **No conventional-commit parsing.** The changelog already records what changed for a user;
  commit messages describe the code, and grind does not ask them to do both.
- **Decided against:** keeping the input as an override; it would let the version disagree with
  the notes again.
