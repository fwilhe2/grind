<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Contributing

[`doc/how-it-is-built.md`](doc/how-it-is-built.md) is how a change is made and what checks it.

## The clean-room rule

This project implements ODF from the OASIS specifications. It is **not** a port of
LibreOffice, and no LibreOffice code is present in it.

LibreOffice's source may be **read**, and facts learned from it may be **cited by file and
line**. Nothing may be copied — not a function, not a table, not a constant list, not a
reworded line-by-line transcription. "I retyped it" is copying.

Every fact derived from reading LO goes through a **spec document first**
(`doc/ods-format.md` is the template), and only then into code. If a behaviour is worth
implementing, it is worth one sentence in the spec saying what it is and where it was
observed. This is what makes the work auditable by someone who wasn't there — and it is why
the project can be licensed freely at all. A port would have been bound to LibreOffice's
MPL-2.0 forever; a clean-room implementation is wholly ours to license.

## Licensing and REUSE

The **code** is **AGPL-3.0-or-later** — network use counts as distribution (§13), so a
modified version offered as a hosted service must publish its source. Everything that is not a
program is licensed for what it is used for:

| What | Licence | Why |
|---|---|---|
| Code: every crate, the shells, build, CI and test code | AGPL-3.0-or-later | The product |
| Prose: `doc/`, the READMEs, the user guide, this file, `CLAUDE.md` | CC-BY-4.0 | Prose is quoted, translated and excerpted; a program's copyleft fits none of that |
| What is meant to be copied: `examples/`, `.vscode/` | MIT | A model somebody starts from an example owes a line of credit, not this licence |
| Data and what `grind init` seeds: the test fixtures, `cli/templates/` | CC0-1.0 | A fixture goes into a bug report; a seeded `.gitignore` is the person's own from the start |
| Anything vendored | Its upstream's | Not ours to restate |

`REUSE.toml`'s opening comment is the same table, and `core/tests/third_party.rs`'s
`OURS_OTHERWISE` lists the shipped files of ours that are not AGPL, so they are not mistaken
for a third-party component. Contributions are accepted under the licence of the file they
change.

**[REUSE](https://reuse.software) compliance is enforced in CI.** Every file — source, docs,
config, generated — carries machine-readable copyright and license information. Before you
push:

```sh
reuse lint
```

Adding a file means annotating it, with the licence the table above gives it:

```sh
reuse annotate --copyright "Your Name <you@example.com>" \
               --license AGPL-3.0-or-later path/to/file.rs   # CC-BY-4.0 for a doc, MIT for an example
```

Files that cannot carry a header (generated output such as `Cargo.lock`) are declared in
`REUSE.toml` instead.

### The two files you must not annotate in place

`doc/OpenDocument-v1.4-schema.rng` and `doc/OpenDocument-v1.4-os-part4-formula.html` are
OASIS specifications, redistributed verbatim. They are **not** open source. The OASIS IPR
Policy permits copying and redistribution, but states that the document *"may not be modified
in any way, including by removing the copyright notice or references to OASIS"* — and adding
an SPDX header is a modification.

They are therefore marked with `.license` **sidecar** files. If you ever re-download them,
re-add the sidecars; never run `reuse annotate` against them without `--force-dot-license`.

Anything you derive from those documents — `doc/small-group.md` is the worked example —
carries the OASIS copyright line alongside ours, because the OASIS grant for derivative works
is conditional on passing the notice along.

### Third-party code

Every addition is a decision (see `doc/plan.md`), and it must be AGPL-3.0-compatible: permissive
licences (MIT / Apache-2.0 / BSD) and GPL-3.0 are fine, since GPLv3 §13 explicitly permits
combining with AGPLv3. GPL-2.0-**only** is not.

**Every component the programs are built from is listed, with its licence text, in each
window's About and in `grind licences`** (`doc/third-party.md`). The list is generated, so
there is nothing to edit by hand, but it is checked:

- **A crate added, removed or bumped**: `cargo test` fails once and rewrites
  `core/src/third_party/data.rs` while it does. Review the diff and commit it with your change.
- **A crate under a licence nobody has checked yet**: the same test refuses it until the
  licence is added to `ALLOWED` in `core/tests/third_party.rs`, which is the decision above,
  written down.
- **A vendored file under someone else's licence** (a font, an icon, a text): it gets its own
  `LICENSES/` entry and an `SPDX-FileCopyrightText` naming the upstream author, not us.
  Vendored files keep their original headers untouched. It also needs an `Extra` in that
  test claiming its path, or the test fails.

Sources of truth, in order:

1. **ODF 1.4 Part 3** — `doc/OpenDocument-v1.4-schema.rng`, the content schema.
2. **ODF 1.4 Part 4** — `doc/OpenDocument-v1.4-os-part4-formula.html`, the formula language:
   per-function semantics, argument types, implicit conversions, error model.
3. **`doc/ods-format.md`** — clean-room notes on what LibreOffice actually does, where the
   specs leave room and real files disagree. Every entry cites `file:line`.
4. **LibreOffice's test corpus** — as an oracle, never as a source. See below.

Do not use the LibreOffice name or branding in anything user-facing.

## The three loops

LibreOffice is how correctness is checked. `soffice` must be on `PATH` for loop C —
`scripts/soffice-tests.sh` puts the pinned one there for you (`ci/libreoffice-image`, a
container image by digest; needs Docker), which is the version CI judges you by.

| Loop | What | Where |
|---|---|---|
| **A** — read tolerance | every `.ods`/`.fods` in LO's corpus loads without error | `sheet/tests/corpus_read.rs` |
| **B** — formula conformance | recalculate each of LO's 509 per-function fixtures, compare against the cached value in the file | phase 4 |
| **C** — round-trip differential | write a document, convert it with `soffice --headless --convert-to`, read it back, assert semantic identity — and the reverse | phase 3 |

Point them at a LibreOffice checkout:

```sh
GRIND_LO_CORPUS=/path/to/libreoffice/core cargo test
```

Without it the corpus tests skip with a notice rather than failing, so `cargo test` still
works on a machine that has no checkout.

## The rules that carry the weight

Carried over from [fwilhe2/editor](https://github.com/fwilhe2/editor)'s
`doc/shared-core-native-shell.md`. Breaking one is cheap today and expensive later.

1. **Reads go through a windowed API** — `get_viewport(sheet, rows, cols)`. Never a getter
   that hands a caller the whole document.
2. **Undo/redo lives in the core**, as a command pattern whose inverse falls out of the
   action itself.
3. **The core pushes, shells never poll.** Drop the write lock *before* notifying observers,
   or an observer that reads the document deadlocks. There is a test.
4. **Whatever any GUI can do, the CLI can do.** A UI-only feature is a bug.
5. **Do not assume a filesystem.** Every `*_file` function has a `*_bytes` twin.
6. **The core's public API is shaped for Rust.** FFI annotations live in a facade crate.
7. **Every feature must survive a round-trip through LibreOffice unchanged.** Loop C
   enforces this, which is what makes the feature line a gate rather than a preference.

Rule 7 is also the anti-bloat mechanism: if it doesn't round-trip, it isn't done, and if it
isn't on the "in" list in `doc/plan.md`, it doesn't get built.

## A test with every change

A commit that adds a feature or fixes a bug has a test that fails without it. For a fix, the test is the bug as it was
reported. Take the cheapest one that would notice:

| What changed | The test |
|---|---|
| A decision: the core, an import filter, the portable half of a shell | A unit test, or one in the crate's `tests/` |
| What a file holds | A round trip, loop C where LibreOffice reads it |
| A CLI verb | `cli/tests/cli.rs` |
| What a window does | A drive script (`ui_win32/drive/`, the Mac's `--drive`), `ui_web/smoke.sh` in the browser |
| What a window draws | A rendered frame (`--render-to`) with something asserted about it, not a golden picture |
| Logic that only a window test could reach | The logic moves into the core first (`doc/simplicity.md`), and is tested there |

`scripts/has-test.py` checks the commits you have not pushed, and CI those you have. It asks every commit that changes
code and adds a line to `CHANGELOG.md`'s `## Unreleased`. Where there can be no test, the commit's message says why:

```
No-Test: the button's icon only
```

It sees that a test was added, not that it would notice: that is yours to check, by running the test without the change.

## Your editor

The repository is set up for VSCodium (and VS Code) in `.vscode/` and for Helix in
`.helix/languages.toml`: rust-analyzer checks with clippy, so the editor shows the lints CI
refuses, and each editor can start `grind` and the three shells under a debugger.
`doc/contributing-editors.md` is what to install for each, and how to check the Windows or Mac
shell from Linux.

## The language

`doc/rust-idioms.md` is which spelling this code uses where Rust offers several: how a string
is sliced without assuming where its characters are, the newer features the tree uses
throughout, the ones decided against, and the lints CI holds. A new crate opts into those with
`[lints] workspace = true`.
