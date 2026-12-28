<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Releasing grind

A release is **Actions → Release → Run workflow** (`.github/workflows/release.yml`). Its only input
is `dry_run`: build and check everything, publish nothing. Nobody types a version; it follows from
the release notes.

## 1. Which version comes out

`scripts/release-notes.py next` takes the latest release tag and `CHANGELOG.md`'s `## Unreleased`.
The highest heading with a line under it decides:

| Highest heading with a line | Before 1.0 | From 1.0 on |
|---|---|---|
| *Breaking changes* | minor: 0.9.0 → 0.10.0 | major: 1.0.0 → 2.0.0 |
| *Changes* | patch: 0.9.0 → 0.9.1 | minor: 1.0.0 → 1.1.0 |
| *Fixes*, or no line at all | patch: 0.9.0 → 0.9.1 | patch: 1.0.0 → 1.0.1 |

**Main's own version is a floor.** Main carries the next version with `-dev` (`Cargo.toml`,
`[workspace.package]`). Where that is higher than the computed version, it is what gets released.

To see what the next release would be, and the lines that decide it, from a checkout:

```sh
scripts/release-notes.py next
```

The summary of every run says the same, a dry run's included. To change the answer, change the
heading a line is under: `CLAUDE.md`, *Conventions*, has the questions that decide between them.

## 2. A release

1. Read `## Unreleased`: it is published as it stands. The `/prepare-release` skill goes through
   the lines, their headings and the rest of what a release wants checked.
2. Push, and let main's checks pass. The workflow waits for the ones still running, runs one that
   failed or was cancelled again, up to four attempts in all, and refuses if it still fails. Push
   nothing while it waits: a main that has moved on is refused too.
3. Run the workflow, first with `dry_run` if a workflow it calls has changed. A dry run does not
   wait for main's checks: it warns about those that failed or are still running, and goes on.

It then sets the version, tags it, and starts the next `-dev` with an empty `## Unreleased`.

- **A build failed after the tag was pushed:** *Runner retry* runs the failed jobs again by itself,
  up to three times, and up to nine when all they lacked was a runner or the network. Only when it
  has given up is it yours: `gh run rerun <run> --failed`, which builds from the tag. A new run would
  release the version after it and leave this one a draft.
- **A second release straight after the first** is refused until something is pushed: no checks ran
  on the commit the workflow itself made.
- **A version that went out wrong** is put right by the next release, never by moving its tag.

## 3. Going to 1.0

No changelog line leads to 1.0: before it, even a breaking change only raises the minor version. It
takes a commit of its own that raises the floor.

1. Write `doc/stability.md`, which says what 1.0 promises to keep
   (`issues/what-1-0-promises.md`). Nothing in the workflow checks that it is there.
2. Set main's version, which wants [cargo-edit](https://github.com/killercup/cargo-edit)
   (`cargo install cargo-edit`):

   ```sh
   scripts/set-version.sh 1.0.0-dev
   git commit -am "Start 1.0.0-dev"
   ```

3. Push, and release as in §2. From here every release is 1.0.0, whatever the changelog says, until
   1.0.0 is out.

Changed your mind before that release? `git revert` that commit and push. The script cannot do it:
it only raises a version.

Afterwards one line under *Breaking changes* makes the next release 2.0.0, so read that heading
before every release.

This is the only time the version is set by hand. Otherwise only the release workflow runs
`scripts/set-version.sh`.
