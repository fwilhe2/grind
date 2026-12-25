<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# 1.0 says what it promises to keep

## Problem

grind is at 0.8, and nothing says what 1.0 would mean. Releases already sort changes under
*Breaking changes* (`CHANGELOG.md`; 0.8.0 had a section of them), but nothing says what counts as
breaking, or which surfaces a script, a generator or another program may rely on. Each of these is
a contract today only by accident:

- **The CLI.** Verbs, flags and the exit statuses `grind --help` lists (`cli/src/args.rs`, 0–4).
- **`--format json`.** Every verb's output is a JSON shape. The failure object is documented
  (`{"error":{"kind",…},"exit"}`); the success shapes are not, and carry no version.
- **The settings file**, `settings.kdl`, and its `GRIND_` variables (`doc/settings.md`).
- **The generator language**: the `.grind`/Rhai API `grind build` and `grind test` run
  (`doc/dsl.md`, `doc/generator-spec.md`). A generator written for 0.8 has nothing to say which
  grind it needs.
- **The projection** (`grind project`, `doc/projection-*.md`), which people commit to git as
  `textconv` output.
- **`grind serve`'s API**, which reports `protocol: 1` (`server/src/lib.rs`), though page and
  server are always the same build (`doc/server.md` §2).
- **The crates.** clerk takes `grind-open` as a git dependency and calls `grind_open::text`
  (`CLAUDE.md`, "Outside this repository"). Nothing is on crates.io, and public items are removed
  rather than deprecated.
- **The files grind writes.** These are ODF and validate (R2). What grind promises about them
  beyond that (that a file written by 1.0 opens in 1.x, that 1.x never writes `calcext:` unasked)
  is unstated.

Without a list, a 1.x release cannot tell a fix from a break, and 1.0 has no definition of done.

## Proposal

A short normative document, `doc/stability.md`, that names each surface as **kept**, **kept with
notice** or **free**, and says what a break of a kept surface costs (a major version). Then the
work that makes each kept promise checkable.

Decisions to take in the document, each with a recommendation to argue over:

- **CLI verbs, flags and exit statuses: kept.** `cli/tests/parity.rs` already lists every verb.
  A snapshot of `--help`'s verb and flag list in a test makes an accidental removal fail.
- **JSON output: kept, versioned.** Each verb's success shape is written down, and the object
  gains a top-level `"version": 1`. New fields are additions; a removed or renamed field is a
  break. One test per verb holds its shape.
- **Settings: kept.** A name that disappears is read and ignored with a warning, never an error.
- **Generator language: kept, with a version a script can ask for.** A `.grind` file may say
  which grind it needs (`requires`), so a 1.x adding functions does not break old scripts and a
  newer script fails clearly on an older grind.
- **Projection: kept with notice.** It is a view for diffs, not a format; a change is announced
  in the CHANGELOG, and `grind project` of the same document stays deterministic.
- **The server API: free.** Page and server are one build. `protocol` stays as a mismatch check.
- **The crates: free.** No semver for library users. clerk pins a commit, and a breaking change
  there is named in the commit message, as now.
- **Written files: kept.** A document written by 1.0 opens in every 1.x and saves without loss,
  and the loop C and R2 checks already cover the writing side.
- **What 1.0 needs besides the promise**: the list of issues that must close first, linked here
  and kept as short as the promise allows.

## To do

- [ ] `doc/stability.md`: every surface, its class, what a break costs; the list of issues 1.0
      waits for. Decide each recommendation above.
- [x] CLI: a test that holds the verb and flag list: `cli/tests/data/commands.txt`, held by
      `cli/src/args.rs`.
- [ ] JSON: write down each verb's success shape; add `"version"`; a test per verb.
- [x] Settings: an unknown or retired name warns and is ignored; a test. Built with the settings
      file: "… is no setting; did you mean …?", and `cli/tests/settings.rs`'s
      `names_that_are_no_settings_are_pointed_out` (fb44fbfc).
- [ ] Generator: `requires` in a `.grind` file, checked by `grind build`, `grind test` and
      `grind lint`; `doc/dsl.md`; the language server's completion and diagnostics.
- [ ] `CONTRIBUTING.md` and `CLAUDE.md`: what makes a change *breaking*, pointing at the document.
      A breaking change making a major release is `doc/releasing.md` §1.
- [ ] `CHANGELOG.md` for the JSON `version` field and `requires`; user guide via `grind text`.

## Caveats

- **The promise must be small enough to keep.** Every surface listed as kept is a test to write
  and a cost on every later change. Mark a surface free if nobody relies on it yet.
- **Not semver for the crates.** grind is an application; its libraries have one outside caller.
- **Out of scope:** what features 1.0 has. That is the list the document links, filed one issue
  each (`issues/sheet-comments-links-validation.md`, `issues/open-off-the-ui-thread.md`).
