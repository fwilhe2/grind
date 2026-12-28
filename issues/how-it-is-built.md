<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# One page shows how grind is built and checked

## Problem

How grind is made is spread over more than sixty documents. `CLAUDE.md` has most of it, written for an agent that is
about to change something. Somebody who wants to know whether the code can be trusted has no place to start.
`doc/plan.md` opens with a path on the author's machine and a file that is no longer in the repository.

## Proposal

`doc/how-it-is-built.md`, ten minutes to read: who decides what, how a change goes from an issue to a release, what
stops a wrong one, and real faults with the check that caught each. It also says what the checks do not catch.
Every claim points at a file, a commit or a run.

## To do

- [ ] The page.
- [ ] `doc/plan.md` without the path and the missing file.
- [ ] `CLAUDE.md` and `CONTRIBUTING.md` point at it. The README is the author's.

## Caveats

- Numbers go stale. The page has few, and says when each was taken.
- It describes; the rules stay where they are.
