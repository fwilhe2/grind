<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# How grind is built, and what stops a mistake

For somebody deciding whether to trust this code. Ten minutes; every claim names the file, commit
or run to check it against. It describes: the rules themselves are in [`CLAUDE.md`](../CLAUDE.md)
and [`CONTRIBUTING.md`](../CONTRIBUTING.md).

## 1. Who does what

One person directs grind and AI agents write the code. The agents' commits say so in a
`Co-Authored-By` line: 2,133 of 2,419 by 2026-12-28.

**The author decides** what grind is and is not (`doc/not-doing.md`), what is worked on, what a
window should feel like, every new licence or dependency with unusual terms, and when to release. The
README is the author's own writing: a hook refuses an agent's edit to it
(`.claude/hooks/protect-readme.sh`).

**An agent does** the reading, measuring, code, tests, documents and commits, under `CLAUDE.md`,
which it reads at the start of every session.

No second person reviews each change, and most go straight to `main` without a pull request. So
the project does not rest on somebody having read the code closely. It rests on checks that run whether or
not anybody is looking, and on their not being written from the same opinion as the code. §3 is about that,
and §5 about where it falls short.

## 2. How a change goes from an idea to a release

1. **An issue** is a file in [`issues/`](../issues): the problem, a proposal, the decisions it needs, boxes
   to tick. It is reviewed like code, and the commit that finishes it deletes it.
2. **Facts come before code.** How LibreOffice or Office behaves is measured or read, and written with its
   source into a format note (`doc/ods-format.md`, `doc/odt-format.md`, …). A fact marked `UNVERIFIED` may
   not be implemented. LibreOffice's source may be read and cited, never copied: the clean-room rule.
3. **The core before the windows.** State and logic live in shared crates; each window only draws and
   forwards what was done to it. A feature is testable without a screen, and whatever a
   window can do the command line can do too (`cli/tests/parity.rs`).
4. **The commit** carries the code, its tests, the user guide and the line in `CHANGELOG.md`.
5. **CI** builds and tests it on Linux, Windows, macOS and in a browser, with warnings as errors.
6. **A release** is one button (`doc/releasing.md`). The version is computed from the changelog, not chosen.
   It refuses unless main's checks pass, builds from the tag, and holds every binary to the
   commit it came from.

## 3. What stops a wrong change

A test written by whoever wrote the code repeats that writer's misunderstanding. Most of what follows has its
answer from somewhere else.

**Another program's answer.** LibreOffice, at a pinned version, is the oracle.

| Check | Where |
|---|---|
| Every spreadsheet and text document in LibreOffice's own test corpus opens | `sheet/tests/corpus_read.rs`, `text/tests/corpus_read.rs` |
| Its formula documents, calculated by grind, give the values LibreOffice saved | `sheet/tests/corpus_eval.rs` |
| What grind writes, LibreOffice reads and writes back the same, and the other way round | `sheet/tests/roundtrip.rs`, `text/tests/roundtrip.rs` |
| Formulas made up at random come out the same in both | `sheet/tests/loop_e.rs` |

**The standard.** The vendored spreadsheets, saved again, are validated against ODF's published schema
(`sheet/tests/kb.rs`).

**The user's own file.** Every kind of edit is made in every vendored document, and saving must lose nothing the
file held; what cannot be kept is refused, not dropped (`sheet/tests/never_worse.rs`,
`text/tests/never_worse.rs`).

**Inputs nobody thought of.** Property tests make up sequences of edits and undo them again
(`sheet/src/properties.rs`); fuzzing feeds the readers damaged files every week; for dates, column letters and moving
references, Kani proves nine properties for every input in range rather than for samples
(`doc/differential-fuzz.md`).

**The tests themselves.** Mutation testing changes the code in small ways and lists what no test noticed
(`scripts/mutants.sh`). It is read, not used as a gate: a percentage as a target gets tests written for
the percentage.

**The promises.** Rules that would otherwise erode are tests: grind talks to no other computer
(`cli/tests/local_only.rs`), no document type's words reach the shared core (`core/tests/generic.rs`), and code that
exists twice may only become less (`cli/tests/simplicity.rs`).

**Ratchets.** Where a check does not pass everywhere, the number that does is written down and may
only rise. Loop E matches 1,375 of 1,500 formulas (2026-12-24, `8cb9bebe`): the rest is
visible, not hidden.

## 4. Mistakes that were made, and what caught them

- **A total could be saved as a different number.** `=666666666666666666666` was written with the
  fifteen digits a cell shows. Fuzzing found it (2026-12-21, `doc/differential-fuzz.md`, part II).
- **Renaming a sheet lost its filter, conditional formats, frozen rows and print ranges.** Every feature had tests;
  none did the two together. The property tests did on the day they were added (`ae67f85a`).
- **1.005 with two decimals showed 1.00.** Mutation testing showed how few tests stood at the edges of a
  function, so 1,360 such formulas were measured in LibreOffice; this was among what differed (`ea01e983`).
- **A numbered heading inside a list lost its number on saving.** The check that pages set again after an edit equal
  pages set from nothing found it, though it was written for something else (`16d3628f`).
- **`=EDATE(1;1E18)` gave nonsense** in a release build and a crash in a debug one. A trial of formal proofs found
  it (`1cfcc612`).
- **A refused import had already changed the document**, with nothing to undo. Reading the code for places that break this rule
  found it, and a property now holds it (`19b27b17`).
- **The 0.11.0 release failed.** In the browser, renaming a document and at once doing something else could be refused with
  "Still busy". The smoke test met that only sometimes, and did on the commit to be released. The fault was
  fixed, the test now runs with a slow server so it fails every time (`7b7a574a`), and the
  release waits for main and retries what it can (`f090ce6d`).

What each left behind matters more than the fix: a test that fails without it.

## 5. What the checks do not catch

- **Whether it is pleasant to use.** Nobody new to grind has been watched using it
  (`issues/watch-people-use-it.md`). What the windows explain well is so far an opinion.
- **Screen readers in spreadsheets.** The browser, the GNOME and the Windows app have a grid a screen reader can
  explore, and CI reads each back as one would; nobody has listened to any of them yet. The Mac window speaks the
  active cell only (`issues/spreadsheets-for-screen-readers.md`).
- **The Windows window's own code.** `ui_win32/src/win.rs` has 11,605 lines and no test of its own (2026-12-28).
  CI compiles it and draws frames; the logic it can share is tested elsewhere.
- **The Mac, by hand.** It is built and driven on CI's machines, and seldom seen by a person.
- **What LibreOffice gets wrong too.** Where it is the only source, its mistake becomes ours. The standard
  outranks it where the standard speaks.
- **A misread requirement.** Checks hold what was asked for. Asking for the wrong thing passes them all.

## 6. Look for yourself

```sh
git log --stat -5                                # what a change looks like
cargo test                                       # needs nothing but Rust
scripts/soffice-tests.sh                         # against LibreOffice; needs Docker
```

[`issues/`](../issues) is what is open, `doc/simplicity.md` what keeps the code small, and
[CI](https://github.com/fwilhe2/grind/actions) how the last commit did.
