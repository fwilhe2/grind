---
name: tidy-issues
description: Clean up issues/. Checks every open To-do box against the code, git history and CI, ticks what is done, drops what no longer applies, corrects stale facts, deletes finished or obsolete issues, and asks the user only for decisions the repository cannot answer (a review that is due, a product call). Use when the user asks to clean up, tidy, review, prune or go through the issues, or asks which issues are done or still relevant.
---

# Tidy the issues

Issues are files in `issues/` (`CLAUDE.md`, *Conventions*): a box is ticked by the commit that did
the work, and the commit that finishes an issue deletes the file. Work lands without that
happening, boxes outlive their reasons, and some boxes are reviews that fall due on a date. This
skill brings the files back in line with the repository.

**Settle everything the repository can answer yourself.** Ask the user only when the answer is a
judgment or a fact you cannot get: whether a report was useful to them, a product call, or
dropping something they asked for. Bring evidence to every question.

Implementing is out of scope. A box that is open and still relevant stays open, even when it
looks small.

## 0. Where things stand

```sh
git fetch -q && git status -sb             # work on main, up to date; leave others' changes alone
ls issues/
date +%F                                   # today, for boxes that fall due
```

With arguments, tidy only the issues named; otherwise tidy all of them.

## 1. Read each issue and sort its open boxes

For each file, read it whole, then for each `- [ ]` box decide one of the following, from
evidence:

- **Done.** The thing it names exists and does what the box says. Look in this order:
  - `git log --oneline --since=<the box's date> -- <paths it names>`;
  - `git log -S'<identifier>'`;
  - `grep -rn` for the function, test, file, flag or doc line;
  - `gh run list --workflow <file>` for a workflow that should exist or have run;
  - running the one named test when the box claims a test passes.

  Tick it and add the evidence in the box's own words: the commit, the path or the number.
  Partly done: say what is done in the box and leave it open.
- **No longer applies.** The code or area it is about is gone, `doc/not-doing.md` or a later
  decision rules it out, another issue covers it, or the problem it guards against cannot happen
  any more. Delete the box, and give the reason in the commit message. If the reasoning matters
  for later, add one line to *Caveats*.
- **Due.** A review with a date or a delay ("after a month", "once the first run is in"). Find its
  start with `git log --format='%as %h' -S'<words of the box>' -- issues/<file> | tail -1`.
  - Not due yet: leave it alone, and note the due date in the report.
  - Due: gather what the review asks about before asking the user:
    - the workflow's runs and conclusions;
    - commits since the start date that cite the report or fix what it found;
    - what the latest report says, from its downloaded artifact.

    Settle it yourself if the evidence answers it, for example "it found X, fixed in abc123". If
    the question is whether the user found it useful, ask.
- **Open.** Still relevant and not done. Leave it, but correct any stale facts in it (next step).

## 2. Check the issue's facts

- Every path, test name, function and doc section the issue cites still exists (`ls`, `grep`).
  Update one that moved; for one that is gone, decide what that means for the issue.
- Numbers it states (counts, timings, misses) are as of when they were written. Change them only
  if a newer measurement is at hand. Do not re-measure anything that takes more than a few
  minutes.
- The *Problem* section is still true. If it has been solved some other way, the issue is
  finished.

## 3. Decide the issue as a whole

- **Every box ticked**, and no due review left: the issue is finished. Delete the file.
- **Problem no longer true**, or the area has been removed or ruled out: delete the file, with the
  evidence in the commit message.
- **Two issues covering the same ground**: merge the open boxes into one and delete the other.
- When deleting, `grep -rn 'issues/<slug>' --exclude-dir=target .` and update every reference:
  docs, other issues, `CLAUDE.md`, and any memory notes.

## 4. Ask, once, in one batch

Collect every question that remains and ask with `AskUserQuestion`: at most four per call, each
standing on its own (the issue's name, the evidence in a sentence, the choices). Where you have a
recommendation, put it first and mark it. Never ask what the repository answered.

Typical real questions:
- A due review of a report: keep it, change it, or take it out (`doc/simplicity.md` rule 7).
- A box that only the user can confirm: something seen on a real Mac, a decision they reserved.
- Dropping a box or issue the user asked for explicitly, when the reason it no longer applies is
  a judgment rather than a fact.

Apply the answers. When the answer is to take a report out, delete its workflow, script and
`CLAUDE.md` line in the same commit as the issue.

## 5. Commit and report

- One commit per issue changed, `Issues: <slug>: <what happened>`. Each commit names its
  evidence: the commits that did the work, and the reason a box was dropped. Stage the paths
  explicitly (`git add issues/<file>`, or `git rm`); never `git add issues`.
- Never touch `README.md` or `README.fodt`. If an issue's status makes a line there wrong, quote
  the line to the user.
- Tidying issues is not a user-visible change, so it adds no `CHANGELOG.md` line.
- Push after the commits (`CLAUDE.md`: push to main, no pull requests).

Then report a short table, one row per issue: ticked, dropped, deleted, unchanged, and the next
due date of any review left open.
