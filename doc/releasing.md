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
2. Push. Main's checks need not have finished, or passed: the workflow sees to that itself (below).
3. Run the workflow, first with `dry_run` if a workflow it calls has changed. A dry run does not
   wait for main's checks: it warns about those that failed or are still running, and goes on.

It then sets the version, tags it, and starts the next `-dev` with an empty `## Unreleased`.

- **Six files are attached a second time without the version in their names**
  (`.github/scripts/unversioned.sh`): the Windows and Mac installers, and the spreadsheet's and the
  word processor's `.deb` and `.rpm` for x86_64. A link such as
  `https://github.com/fwilhe2/grind/releases/latest/download/grind-x86_64.msi` fetches the newest
  published release's and never needs an edit. Such links are on other people's pages, so these names stay.
- **A second release straight after the first** is refused until something is pushed: there is
  nothing new in it.
- **A commit with `[no ci]` on top of main** has no checks, so the release starts them itself after
  five minutes and waits for them like any others. It takes that much longer.
- **The run is not meant to go on:** cancel it while it runs, and it stays cancelled; delete it once it
  has failed, or it is taken up again for as long as it says below.
- **A version that went out wrong** is put right by the next release, never by moving its tag.

### When main is red, or GitHub has a bad day

Nobody has to watch a release or press *Re-run failed jobs*. `.github/scripts/reruns.py` asks of
every failed job why it failed, from GitHub's own remark on it and the end of its log: no runner took
it or its runner was lost, the network failed, or the job itself did.

**Before the tag**, the release waits up to 280 minutes for main's checks to pass, and runs failed
ones again:

| Why a check failed | What the release does |
|---|---|
| no runner, or a lost one | runs it again for as long as it waits |
| the network | runs it again, ten minutes apart, up to eight times |
| by itself, or cancelled | runs it again twice, in case it was chance, then **refuses** |

When something newer is pushed to main meanwhile, it goes on with that. When GitHub does not get there
in time the run fails, but is not refused, and is taken up again like any other.

**After the tag**, *Runner retry* (`runner-retry.yml`) runs the failed jobs again, which build from
the tag. It looks at a run when it ends, and every hour at the newest release and main's newest checks,
so it also gets over an outage that lasts, or that took a retry with it:

| Why a job failed | At once | Then hourly, until attempt |
|---|---|---|
| no runner, or the network | up to attempt 10 | 40 |
| by itself or by hanging, in a release | up to attempt 4 | 16 |
| by itself or by hanging, on main | left alone | left alone |

What is left for a person is a fault that is ours:

- **A refused release**: the run's annotation *Release refused* says which check fails. Fix it, push,
  and start a new release.
- **A build that fails every time after the tag**: the release stays a draft and nobody sees it. Fix it
  on main and release again, which makes the version after it, and delete the draft.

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
