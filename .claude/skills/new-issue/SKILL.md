---
name: new-issue
description: Create a new issue as a Markdown file in issues/. Interviews the user about what they want, challenges assumptions against the repo and its rules, then writes issues/<slug>.md. Use when the user asks to file, open, create or write up an issue, a ticket, or "something to do later".
---

# Create a new issue

Issues in this repository are files in `issues/`, one per issue, deleted by the commit that
finishes them (`CLAUDE.md`, Conventions). This skill turns what the user has in mind into one.

## 1. Ask what they want

If the request already says what the issue is, restate it in one sentence and go on. Otherwise
ask, with `AskUserQuestion` where the answers are choices and in plain text where they are not:

- What is wrong or missing, as someone using grind would notice it?
- Who notices it: which document type (sheet, text, both), which clients (GNOME, Windows, Mac,
  browser, terminal, CLI)?
- What would done look like?

Ask at most two or three questions per round, and stop asking once the answers would not change
the issue.

## 2. Look before writing

Read what the issue touches, so it states facts rather than guesses:

- `ls issues/`: is there one already? Then offer to update it instead.
- The code and `doc/` for the area: what exists, what is half-built, what is decided against.
  `doc/not-doing.md` is the product line, `doc/simplicity.md` the rules for adding anything,
  `doc/feature-matrix.md` which client has what.
- `grep -rn 'TODO:\|ponytail:'` near the code: a known ceiling is often the issue already.

## 3. Challenge it

Before writing, say plainly where the request runs into something, and ask how to resolve it.
Look for at least these:

- **Is it already there?** Partly built, behind another name, or reachable another way.
- **Does it cross the product line?** `doc/not-doing.md`, R1–R12 in `doc/plan.md` and the
  suite docs (no network: R12; ODF semantics: constraint 2; clean room: constraint 1).
- **Is it a facts problem first?** Anything about how LibreOffice or Office behaves has to be
  measured and cited in a format note before code; unmeasured is `UNVERIFIED`.
- **Is it smaller or larger than it sounds?** Every client, the CLI (R9), the user guide, the
  CHANGELOG, a sample line, loop C. Say which of these it really needs.
- **Is the stated fix the real problem?** Ask what the user was trying to do when they hit it.
- **One issue or two?** Split anything with independent parts.

Disagree when there is reason to, with the reason. Keep going until the user agrees on scope;
then summarize the issue in a few lines and ask for a go-ahead before writing the file.

## 4. Write it

`issues/<slug>.md`, the slug short, lowercase, hyphenated (`numbered-lists.md`). Shape:

```markdown
<!--
SPDX-FileCopyrightText: <year> Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# <Title: what will be true when it is done>

## Problem

What is wrong or missing today, with file and doc references for every claim.

## Proposal

What to build, and the decisions it needs, each named as a decision.

## To do

- [ ] Steps in the order they land: facts and decisions first, the core before the shells, then
      CLI, docs (`CHANGELOG.md`, user guide via `grind text`), samples and tests.

## Caveats

What could go wrong, what is out of scope, and what was decided against while writing this.
```

Write it plainly, in the repository's prose style, with no internal notes about the
conversation. Then show the user the path and ask whether to commit it. Commit only the issue file
(`git add issues/<slug>.md`), never `git add issues`.
