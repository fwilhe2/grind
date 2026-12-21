---
name: suggest-task
description: Survey issues/ and suggest what to work on next, sized to the time, attention and tokens the user has: a quick win, a medium piece, or a large task, each with its next concrete step and what it needs from the user. Treats an issue as a proposal, not a decision, and suggests scoping where one is undecided. Read-only. Use when the user asks what to do next, what to work on, for a quick win, for something bigger, or how to use the time or tokens they have.
---

# Suggest a task

The user wants the most out of a session: sometimes a quick win that needs little attention,
sometimes a large piece of work while there is time and budget for it. This skill reads
`issues/` and the repository, and proposes a few tasks at different sizes. The user picks.

**An issue is a proposal, not a decision.** Being written down does not mean it will be built, or
built as written. Treat each issue's *Proposal* as open to question, and suggest scoping an issue
before building it when it is undecided, too large, or close to `doc/not-doing.md`.

The skill changes nothing: it does not tick boxes, edit issues, or start the work. Bringing the
files up to date is `/tidy-issues`.

## 0. What the user has

Read the request for a size or budget: "quick", "something small", "I have the evening", "a big
one", "while I'm away". Unattended or away means work that needs no decisions on the way. If
nothing is said, suggest one task for each size; do not ask.

```sh
ls issues/ && date +%F
git log --since='14 days ago' --format='%as %s' -- issues/    # momentum: what moved recently
```

## 1. Read every issue and size its next step

For each issue, read the whole file, then record the following.

- **Progress**: open and ticked boxes. A nearly finished issue is cheap to close, and closing it
  is worth more than starting another.
- **The next step**: the first open box that can be done now. Often a large issue has a small
  first step, such as a measurement, a fact for a format note, a decision, or one crate. That
  slice can be the quick win; suggest the slice, not the whole issue.
- **Decided or not**:
  - Does the issue name decisions ("Decide A or B", "Decisions:", recommendations "to argue
    over")?
  - Does the proposal touch `doc/not-doing.md`, `doc/simplicity.md` rule 3 or 7, or the
    requirements R1–R12?
  - Is it someone's idea that was never confirmed?

  An undecided issue's next step is a **scoping session** with the user: little code and few
  tokens, but their attention. It can also end with the issue deleted.
- **Size**, from what the remaining boxes touch:
  - **S**: one crate, no clients, no oracle measurement; under an hour, a modest share of a
    session's tokens. A test, a doc fix, one box of an open issue, a due review.
  - **M**: core and CLI, or one client; possibly a measurement against `soffice`. A session.
  - **L**: every client (`doc/feature-matrix.md`), the format notes first (clean room: measured,
    cited, never `UNVERIFIED`), loop C, the user guide. Several sessions; worth starting only with
    time and budget to reach a commit that stands on its own.

  Count the parts:
  - "every window and the terminal" means five shells;
  - "facts" means oracle runs;
  - a Mac or Windows box means CI round trips or screenshots under Wine.
- **What it needs from the user**:
  - nothing (it can run unattended);
  - a decision;
  - a look at a real screen (Mac, GNOME), hardware, an account, or a dispatch they must approve.
- **Blocked**: waiting on another issue, a workflow run still going, a dependency (such as the
  usvg pin), or a date ("after a month"). Do not suggest blocked work; name the block once if it
  is about to clear.

Outside `issues/`, a few sources give quick wins. Mention them only where they fit the size asked
for:
- a due review;
- the latest mutants or coverage report's top file (`mutants.yml`, `coverage.yml` runs);
- a red push check on main (`gh run list --branch main --limit 10`);
- `grep -rn 'TODO:' --include='*.rs'`.

## 2. Rank

Within each size, prefer:
1. what finishes an issue, or unblocks another;
2. what the user can leave alone: no decision, no hardware;
3. what someone using grind would notice (`CHANGELOG.md`-worthy) over internal work;
4. what moved recently, while its context is fresh.

Rank lower what is undecided, unless the task is the scoping itself. Rank lower what crosses many
clients when the time is short.

## 3. Suggest

Present at most three suggestions per size asked for, or one per size when nothing was asked.
Each suggestion is a few lines:

- **The task**: the issue and the slice, in one line.
- **Size**: S, M or L, and why (what it touches).
- **Needs from you**: nothing, a decision (name it), or a look at something.
- **Done means**: the commit it ends with and the boxes it ticks.

Then list, briefly:
- **Scope first**: issues worth questioning before anyone builds them, each with the question.
  Example: "is this still wanted, given X in `doc/not-doing.md`?"
- **Waiting**: blocked items and their dates.

Finish with `AskUserQuestion`: which suggestion to start, with the recommended one first, or
none. If one is chosen, read its issue again and start it under the usual rules
(`CLAUDE.md`, *Conventions*). A scoping choice starts as a conversation, not code.
