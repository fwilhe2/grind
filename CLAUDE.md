# CLAUDE.md

Guidance for Claude Code in this repo. Keep it short: the reasoning behind a piece of code lives
in that code and in `doc/*.md`, and the history lives in git. Read those when touching an area.

<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

## What this is

An ODF-native office **suite**: one shared core, one crate per document type, native shells, a
feature list that ends. Not a port of LibreOffice and contains none of its code. `README.md` has
the pitch, `CONTRIBUTING.md` the contributor rules, `doc/plan.md` phases 0–9 and `doc/suite.md`
phase 10.

- **`grind sheet`** — the spreadsheet, complete through phase 9.
- **`grind text`** — the word processor: reads, writes, edits by block and by caret, tables,
  Markdown in and out, PDF export, page breaks and page setup. Every graphical shell edits on the
  printed pages themselves (`doc/page-model.md`): `grind-print` sets them and its raster is the
  screen. Not built: a session (no `undo` across CLI invocations), table styles and
  `table:formula`, editing footnotes and fields (both are read and printed), style definitions,
  RTL.
- **Import filters**, one way in and never out: `.xlsx` (`grind-xlsx`), `.docx` (`grind-docx`).
- **Shells**: GTK (one per document type), terminal, browser, Windows, macOS.
  `doc/feature-matrix.md` is which client can do what.
- **`grind serve`** — a directory of documents behind the browser shell, on 127.0.0.1 only; the
  page probes for it and is the static page without it (`doc/server.md`; where it can run and what that costs: `doc/hosting.md`).

`doc/plan.md`'s "The requirements" (R1–R7) is normative: independence and ODF-native semantics
(R1); everything written validates against the RELAX NG schema (R2, `jing -i`); minimal
boilerplate (R3); `calcext:` opt-in, outranked by R2 (R4); LibreOffice's files read, unknown
properties inert (R5); writing changes as little XML as possible (R6); eight named documents
that must load, vendored in `sheet/tests/data/kb/` (R7). `doc/suite.md` adds R8–R10, `doc/dsl.md`
R11, `doc/local-only.md` R12 (grind talks to no other computer). Strictness on the way out,
tolerance on the way in: several R7 files are schema-invalid and must still load.

## The README is the author's

**Never write `README.md`** — no edit, regeneration, export, restore, move or delete, however small
or obviously right the change. The author writes it by hand, and it has no `.fodt`. When something
in it is wrong or out of date, **say so in your reply**, quoting the line, and leave the fix to the
author. `.claude/hooks/protect-readme.sh` and the deny rules in `.claude/settings.json` enforce
this; do not work around or edit either.

**`doc/user-guide.md` is an export**: edit `doc/user-guide.fodt` with `grind text` and run
`grind text export-md doc/user-guide.fodt --out doc/user-guide.md`, never the `.md` alone.
`text/tests/exported_docs.rs` fails when the `.md` differs from its `.fodt`.

**The user guide is kept current as work lands**, like `CHANGELOG.md`: a change someone using
grind would notice updates the guide in the same commit. Every binary carries it (Help ▸ User
Guide), so its pictures are palette PNGs — run `scripts/user-guide-pictures.py` after adding or
replacing one — and its `#version` paragraph is the workspace version, which only
`scripts/set-version.sh` writes. `exported_docs.rs` holds both. After an edit, `grind text contents
doc/user-guide.fodt --bundled-fonts` brings its table of contents up to date
(`print/tests/user_guide.rs`), before the Markdown export.

## The two constraints that govern everything

**1. Clean room.** LibreOffice source may be *read* and *cited by `file:line`*, never copied.
Every fact learned from reading it goes into a cited spec document (`doc/ods-format.md`,
`doc/odt-format.md`, …) *before* it reaches code. LibreOffice is a conformance oracle and test
corpus, never a source. In the format notes, a fact marked **`UNVERIFIED` may not be
implemented** (`doc/odt-format.md` §5, `doc/xlsx-format.md`, `doc/docx-format.md`).

**2. ODF semantics are the product.** No Excel-oriented libraries with a translation layer —
the divergence (error model, coercion, empty cells, null-date, reference operators, collation) is
semantic, not syntactic. Format-neutral plumbing (quick-xml, zip, petgraph, jiff) can be lazy;
semantics never are.

## Where to read

| Area | Documents |
|---|---|
| ODF itself | `doc/OpenDocument-v1.4-schema.rng` (Part 3), `doc/OpenDocument-v1.4-os-part4-formula.html` (Part 4) |
| Scope lines | `doc/small-group.md` (functions), `doc/function-coverage.md` (the evidence for going past it), `doc/text-core.md` (text elements), `doc/not-doing.md` (the product line), `doc/spreadsheet-habits.md` (the habits the sheet should make easy) |
| Format notes | `doc/ods-format.md`, `doc/odt-format.md`, `doc/chart-format.md`, `doc/xlsx-format.md`, `doc/docx-format.md`, `doc/metafile-format.md` |
| How it is built, for a reader from outside | `doc/how-it-is-built.md` (who decides, what stops a mistake, what the checks miss) |
| Keeping it simple | `doc/simplicity.md` (the rules, and the plan they come with) |
| Core design | `doc/local-only.md` (no network, R12), `doc/text-layout.md` (layout in the core, Path C), `doc/view-modes.md`, `doc/flat-first.md` (in doubt, write the flat form), `doc/conditional-format.md`, `doc/formula-workbench.md`, `doc/calc.md` (the tape), `doc/spelling.md`, `doc/pdf-export.md` (paper is ISO 216, A4 by default), `doc/chart-handling.md`, `doc/insert-rows.md` (what a reference does when rows move), `doc/sort.md` (LibreOffice's sort, measured), `doc/arithmetic.md` (how exact each group of functions is), `doc/fit.md` (what fitting a sheet makes room for), `doc/metadata.md` (authors, and saving anonymously), `doc/recovery.md` (unsaved work after a crash), `doc/translation.md` (an interface in more than one language: `tr!`, `po/`), `doc/settings.md` (the one settings file, its variables, and what outranks what), `doc/delight.md` (the small things that make it pleasant, in build order) |
| Projection and generator | `doc/dsl.md`, `doc/projection-sheet.md`, `doc/projection-text.md`, `doc/generator-spec.md`, `doc/projection-guide.md`, `doc/generator-guide.md`, `doc/editor-setup.md`, `doc/init.md` |
| Import filters | `doc/xlsx-import.md`, `doc/docx-import.md`, `doc/craft-corpus.md` (the compatibility matrix and import timings) |
| Speed | `doc/speed.md` (typing, scrolling, drawing, saving: the figures and the limits CI holds) |
| Shells | `doc/sheet-shell.md` (its "Four surfaces" governs the GTK chrome; `doc/native-chrome.md` is what replaces it, milestone by milestone), `doc/text-shell.md`, `doc/tui-shell.md`, `doc/web-shell.md`, `doc/windows-shell.md`, `doc/macos-shell.md`, `doc/flatpak.md` |
| The sandboxed CLI | `doc/wasi.md` (`grind` as a WASI component: what it can reach, what it cannot do), `doc/headless.md` (running unattended: which build for whose documents, and the samples), `doc/serverless.md` (the conversion service on four platforms) |
| Parity and licences | `doc/cli-parity-sheet.md`, `doc/cli-parity-text.md`, `doc/cli-parity-calc.md`, `doc/feature-matrix.md`, `doc/third-party.md` |
| Releases | `doc/releasing.md` (which version comes out, how to make a release, going to 1.0) |
| The language | `doc/rust-idioms.md` (which spelling, what CI's lints hold, what to do when a toolchain arrives) |

## Commands

```sh
cargo test                                     # the default members: everything without system packages
cargo test -p grind-sheet --test read_values   # one test file
cargo test -- repeated_columns                 # one test by name substring
cargo clippy --workspace --all-targets         # CI gates on it, warnings as errors, with
                                               #   the root Cargo.toml's [workspace.lints]
cargo fmt --all                                # CI gates on --check
RUSTDOCFLAGS=-D warnings cargo doc --no-deps   # CI gates on it, per target as well: Windows,
                                               #   macOS and GTK each have their own run —
                                               #   `grep -rn 'cargo doc' .github/workflows/`
reuse lint                                     # CI gates on it
```

`grind` is the CLI: `grind <app> <verb>`, plus suite-level verbs that read the kind from the file
(`info`, `meta`, `convert`, `lint`, `project`, `diff`) and verbs with no document (`build`, `test`,
`init`, `serve`, `settings`, `guide`, `definitions`, `lsp`, `licences`, `words`, `user-guide`, which
writes the guide every shell's Help opens read-only, and `calc`, the scratch calculator,
`doc/calc.md`). `grind --help` is the full list.

```sh
cargo run -p grind-cli -- sheet new book.ods
cargo run -p grind-cli -- sheet set book.ods A2 '=[.A1]*2'      # ODF syntax, verbatim
cargo run -p grind-cli -- sheet recalc book.ods
cargo run -p grind-cli -- sheet import-csv book.ods data.csv --locale de-DE
cargo run -p grind-cli -- sheet import book.xlsx book.fods
cargo run -p grind-cli -- text import letter.docx letter.fodt --strict
cargo run -p grind-cli -- text export-pdf report.fodt report.pdf --paper a4
cargo run -p grind-cli -- --format json info book.ods
cargo run -p grind-cli -- build examples/budget.rhai -o book.fods
cargo run -p grind-cli -- test examples/budget.rhai
cargo run -p grind-cli -- lint examples/quote.grind
cargo run -p grind-cli -- lsp
cargo run -p grind-cli -- serve ~/Documents --page ui_web/dist    # http://127.0.0.1:8080/
```

Every binary carries everything: no cargo feature turns an import filter, PDF, spelling, the
language server or the server off (`doc/simplicity.md` rule 3).

`examples/sample-sheet.sh` and `examples/sample-text.sh` build a document out of every feature,
through the CLI only, and `cli/tests/cli.rs` runs both. **Add a line there when adding a
capability.**

The same binary as a WASI component (`doc/wasi.md`); the smoke test wants `wasmtime` on `PATH`:

```sh
cargo clippy -p grind-cli --target wasm32-wasip3 -- -D warnings
cargo build --release --bin grind --target wasm32-wasip3
.github/scripts/wasi-smoke.sh target/wasm32-wasip3/release/grind.wasm
```

`target/` grows to hundreds of gigabytes: `scripts/free-disk.py` lists cargo's build folders and with
`--delete` deletes them, and nothing else there (`/free-disk`).

### Shells

```sh
cargo run -p grind-sheet-gtk -- book.fods                 # needs libgtk-4-dev + libadwaita-1-dev,
cargo run -p grind-text-gtk -- report.fodt                #   and is not a default member
cargo run -p grind-sheet-gtk -- book.fods --render-to /tmp/grid.png   # one frame, then exit
cargo run -p grind-tui -- book.fods                       # one binary, both document types
ui_web/build.sh && ui_web/smoke.sh                        # wasm32 + a matched wasm-bindgen-cli; jsdom,
                                                          #   then the page with no server and
                                                          #   with `grind serve`
```

`--render-to` is how a custom-drawn widget gets an assertable output; a drawing refactor is
proved one when the frame comes back byte-identical. Not a user feature.

**Windows** (`ui_win32/`) is checked from Linux, because `cargo check` does not link:

```sh
cargo check  -p grind-win32 --target x86_64-pc-windows-msvc
cargo clippy -p grind-win32 --target x86_64-pc-windows-msvc --all-targets -- -D warnings
cargo clippy -p grind-win32 --target aarch64-pc-windows-msvc --all-targets -- -D warnings
cargo test   -p grind-win32                                # the portable half, on any host
scripts/run.sh win32                                       # link with cargo-xwin, run under Wine
                                                           #   (arm64 Windows on an arm64 host)
scripts/screenshots.sh --windows                           # the real window in a real Windows, photographed
                                                           #   (scripts/windows-vm.sh, installed once from an ISO)
scripts/screenshots.sh --compare                           # which of images/' pictures would change (--images replaces
                                                           #   them: only when the user asks)
env -u DISPLAY wine target/x86_64-pc-windows-msvc/debug/grind-win32.exe book.fods --render-to /tmp/f.bmp
RUN=wine .github/scripts/win32-drive.sh target/x86_64-pc-windows-msvc/debug/grind-win32.exe /tmp/drive
                                                           # ui_win32/drive/'s scripts, played into the window
                                                           #   (COPIES= under Wine: the script's header)
```

`cargo build --target x86_64-pc-windows-msvc` fails here; that is expected (no MSVC). **Run Wine
headless when a crash is possible** — WineDbg otherwise opens on whatever desktop is in front of
you. A screenshot under Wine has caught drawing bugs that review and the tests all missed.

**macOS** (`ui_mac/`): the AppKit half type-checks and lints from Linux; linking needs the SDK and
happens only on GitHub's runners (`artifacts.yml`'s `macos` job). `scripts/mac-remote.sh
renders|drive <script>` drives the latest built `Grind.app` without compiling. A runner
reports back through **annotations**, which the public API serves without credentials.

```sh
cargo check  -p grind-mac --all-targets --target aarch64-apple-darwin
cargo clippy -p grind-mac --all-targets --target aarch64-apple-darwin -- -D warnings
cargo test   -p grind-mac
```

**`scripts/claude-vm.sh`** runs Claude Code in a microVM whose image carries everything CI needs —
`jing`, `soffice`, GTK with Xvfb, the Windows target with Wine, the wasm toolchain, `reuse`
(`doc/claude-vm.md`). `scripts/claude-vm.sh exec cargo test -p grind-sheet --test kb` runs R2's
schema check rather than skipping it.

## The loops

Correctness is checked against LibreOffice, not our own opinion. Loops C, D and E want `soffice`
on `PATH`; `scripts/soffice-tests.sh` puts `scripts/soffice-docker/soffice` first, which runs the
oracle image pinned by digest in `ci/libreoffice-image`. Loops A and B want a LibreOffice checkout
(`GRIND_LO_CORPUS=/path/to/libreoffice/core`) and skip with a notice without one.

| Loop | Asserts | Where |
|---|---|---|
| A | every corpus `.ods`/`.odt` loads | `sheet/tests/corpus_read.rs`, `text/tests/corpus_read.rs` |
| A′, A″ | every corpus `.xlsx` / `.docx` imports and survives our writer | `xlsx/tests/corpus_read.rs`, `docx/tests/corpus_read.rs` |
| B | formula parse, display round-trip, evaluation matches the cached value | `sheet/tests/corpus_parse.rs`, `corpus_eval.rs` |
| C | write → `soffice` → read back is identical, both directions | `sheet/tests/roundtrip.rs`, `text/tests/roundtrip.rs` |
| D, D″ | our import against the oracle's conversion | `xlsx/tests/loop_d.rs`, `docx/tests/loop_d.rs` |
| E | generated formulas, evaluated by us and by LibreOffice | `sheet/tests/loop_e.rs`, `doc/differential-fuzz.md` |
| F | project → read back is the same model | `sheet/tests/loop_f.rs`, `text/tests/loop_f.rs` |
| G′ | the built-in grammar checker over written slips and tempting correct sentences, with a `FLOOR` | `grammar/tests/loop_g_prime.rs`, `doc/grammar.md` §6 |
| Fuzz | no panic on any bytes, and a formula or document reads back as written; weekly, a report (`fuzz.yml`); each finding a fixture | `fuzz/`, `{sheet,text,open}/tests/fuzz_findings.rs`, `doc/differential-fuzz.md` part II |
| Properties | generated edits undo and redo to every state, and save and open as they were (Markdown and addresses too); weekly with 100,000 cases (`fuzz.yml`); each finding a named test | `{sheet,text}/src/properties.rs`, `{sheet,text}/tests/saved_again.rs` |
| Proofs | Kani proves integer properties of dates, column letters and moving references for every input in their range; weekly, a report (`proofs.yml`) | `scripts/proofs.sh`, `#[cfg(kani)]` in `sheet/src/formula/`, `doc/differential-fuzz.md` part III |
| Craft | Office files written by WordCraft and GridCraft, one per feature plus Northstar-style tiers to 200k rows and 1,600 pages: each probe held to `expected.json` both ways, import timed (`craft-corpus.yml`) | `scripts/craft-corpus/`, `doc/craft-corpus.md` |

These never skip: `sheet/tests/kb.rs` (R7, plus R2/R3/R6), `text/tests/libreoffice.rs` (vendored
Writer documents in both forms), `xlsx/tests/ooxmlgen.rs` (Open XML SDK workbooks with a manifest
of expectations; its `PENDING`/`UNSPELLABLE`/`DECIDED_OTHERWISE` tables are checked both ways),
and the function samples (`sheet/tests/function_samples.rs`). Two more run over the vendored
documents always and over a LibreOffice checkout with `GRIND_LO_CORPUS`:
`print/tests/incremental.rs` (pages set again after an edit equal pages set from nothing) and
`print/tests/screen_is_paper.rs` (each page's raster against a PDF renderer's of our PDF).

`scripts/mutants.sh [BASE]` runs cargo-mutants over the library crates' diff from `BASE`
(`.cargo/mutants.toml`, weekly in `mutants.yml`), and `scripts/mutants.sh all [CRATE…]` over every
line of them (`mutants.yml` dispatched with `scope: all`): the changes no test noticed
are a report to read, never a gate. `scripts/coverage.sh` (weekly in `coverage.yml`) is the
lines no test runs, to read beside it: a miss there wants a test, a miss in a line that runs a
stronger assertion. No percentage is a target.

- A `FLOOR` in a loop test is a ratchet: raise it, never lower it.
- Each loop has its documented loosenings and no others; any other exception is a bug in the
  code. A corpus file is never special-cased by name.
- **Adding a function means adding its samples** (`scripts/function-samples.sh`, from odsgen).
  Measure expectations with `table:use-wildcards="true"` in the oracle's document, or
  LibreOffice reads every criterion as a regular expression.

## CI

A binary is built once per platform, and everything that has something to say about it is a
later step in the same job. Debug checks (`ci.yml`, the GTK, Windows and Mac shells' from Linux
among them) and release artifacts (`artifacts.yml`) are the two tiers. `container.yml` builds the images (the CLI's
two, `Containerfile.cli` and the same binary in Debian, `Containerfile.cli-debian`, which
`cli-debian-image.yml` builds again weekly from the newest release; and `deploy/`'s two:
`grind-web-static`, the page alone, and `grind-web-server`, the page with `grind serve` and git)
and drives both browser images as `deploy/`'s Compose files run them;
`documents.yml`, `mac-drive.yml` and `macos-current.yml` (weekly: the shipped Mac build on the
newest macOS) compile nothing and use published binaries; `win32-wine.yml` is dispatch-only;
`serverless.yml` builds `examples/serverless/`'s image and runs it with each platform file's settings;
`setup-action.yml` runs the root `action.yml` (the GitHub Action that installs the released CLI,
`doc/github-action.md`) on every runner kind; `deny.yml` checks Cargo.lock against RustSec on
every push and weekly (`deny.toml`); `has-test.yml` asks every pushed commit with a release note for
its test (`scripts/has-test.py`); `dependabot-third-party.yml` commits the regenerated licence
list on Dependabot's branches; `dependabot-toolchain.yml` merges its pull request for a new Rust
once every check on it has passed; `runner-retry.yml` reruns a run's failed jobs when
they got no runner, lost it or failed on the network, a release's whatever failed, as each run ends and
hourly for main's newest checks and the newest release (`.github/scripts/reruns.py`, tested by
`reruns-test.py`; the rules: `doc/releasing.md` §2). A new workflow goes on its list; registry
pushes retry in place (`.github/scripts/retry.sh`).

Things that bite if forgotten:

- The Rust everywhere is `rust-toolchain.toml`'s, moved by Dependabot (`doc/rust-idioms.md` §5): a
  job runs `rustup toolchain install` after its checkout, then `rustup target add` for a target,
  since the first ignores `--target` once the toolchain is there.
- `cargo deb` is passed `--no-build`, or it builds what it packages.
- `push` is restricted to `main`, and every `rust-cache` has `save-if: main`.
- `cli/tests/packaging.rs` reads `artifacts.yml`: every packaged binary needs its `cargo deb` and
  `cargo generate-rpm` lines, its manifest blocks and its `data/`, and the `grind` meta-package
  (`suite/`) must depend on it.
- `core/tests/third_party.rs` rewrites `core/src/third_party/data.rs` and fails when it was stale.

## Releases

Main carries the next version with `-dev` (`0.1.1-dev`), in `[workspace.package]`; every crate,
the meta-package's pins in `suite/Cargo.toml` and the VS Code extension follow it. Only
`scripts/set-version.sh` changes it, and only the release workflow runs that: never bump a
version by hand or in a feature commit. Going to 1.0 is the one exception (`doc/releasing.md` §3).

A release is **Actions → Release** (`release.yml`, `workflow_dispatch`), whose only input is
`dry_run`. Nobody chooses the version: `scripts/release-notes.py next` computes it from the latest
release tag, the headings under `## Unreleased` and main's own version (`doc/releasing.md` §1).

It waits for main's push checks, starting them on a commit that got none (`[no ci]`) and running failed
ones again, and refuses only when one goes on failing by itself or nothing was pushed since the last
release (`reruns.py main-passed`), commits the release
(`CHANGELOG.md`'s `## Unreleased` filed under the version by `scripts/release-notes.py`), tags
`vX.Y.Z`, commits the next `-dev` with an empty `## Unreleased` and the tag's line count in
`examples/loc/` (`update.sh`), and pushes both atomically.
Then it builds from the tag and attaches the binaries, `artifacts.yml`'s packages, the Windows
shell, the Mac installer and the `.vsix`, pushes the images, attests every file, and publishes.
A dry run does all of it on a scratch branch and publishes nothing; run one after changing any workflow a release calls.

- Pushes made with `GITHUB_TOKEN` start no workflow, so every build is a job of `release.yml`,
  and `artifacts.yml` and `container.yml` are reusable workflows: each checkout in them takes
  `ref: ${{ inputs.ref }}`, or a release ships main's code.
- Every shipped binary is held to the version, commit and clean tree it was built from
  (`.github/scripts/check-version.sh`). Packages carry `-dev` as `~dev` so they sort before
  their release; the Mac bundle and the extension carry the number alone.
- A build that fails after the push: `runner-retry.yml` re-runs the failed jobs, which build from
  the tag, so every job must be able to run twice (`version` finds what it pushed by the commit's
  `Release-Run:` line). A new run
  releases the version after it and leaves this one a draft.
- Images, and the WASI component on ghcr.io (`grind-wasi`, `.github/scripts/wasi-push.sh`): `dev` is
  the newest build of main, `latest` the newest release.

## Architecture

Shared Core / Native Shell. All state and logic live in the core crates; every shell is a
renderer and event forwarder that owns nothing. Rules that are cheap now and expensive to break:

1. **Reads go through `App::get_viewport`.** No getter hands out the whole document, and the
   spreadsheet has no single-cell value getter: one cell is a 1×1 viewport. A sheet viewport
   past `MAX_VIEWPORT_CELLS` is `Error::TooLarge`; a text viewport clamps to the document.
2. **Undo/redo lives in the core.** `Document::apply` returns the action's inverse.
3. **The core pushes, shells never poll.** `App::mutate` drops the write lock before notifying,
   and notifies only when its closure returns `Ok`: an `Err` must leave the state untouched.
4. **Whatever any GUI can do, the CLI can do** (R9, held by `cli/tests/parity.rs` against the
   two `doc/cli-parity-*.md` files).
5. **No filesystem assumptions.** Every `*_file` has a `*_bytes` twin.
6. **Every feature survives a LibreOffice round-trip** (loop C).
7. **Saving never makes an existing file worse.** Untouched parts and elements are carried as the
   file's own bytes (`grind_core::odf::envelope`, each writer's splicing); what cannot be carried
   is refused with `Error::WouldLose`. `sheet/tests/never_worse.rs` and `text/tests/never_worse.rs`
   hold it; their `REFUSED` lists are a ratchet.

**R8: no document type's vocabulary reaches `grind-core`** (`core/tests/generic.rs`). **R11:
nothing that opens a document depends on `grind-build`** (`build/tests/manifest.rs`). **R12: no
network, not even as an option** (`cli/tests/local_only.rs`).

| Crate | Directory | Holds |
|---|---|---|
| `grind-core` | `core/` | Generic ODF: the package, namespaces, the tolerant reader, `Form`, style primitives, locale, colour, `kind`, line layout, the projection container, lint diagnostics |
| `grind-sheet` | `sheet/` | The spreadsheet: model, column store, ODS reader/writer, number formats, styles, the OpenFormula engine, `App`, projection |
| `grind-text` | `text/` | The word processor: block model, addressing, ODT reader/writer, `App`, projection, Markdown |
| `grind-build` | `build/` | The Rhai generator and its sandbox (`grind build`, `grind test`) |
| `grind-ooxml` | `ooxml/` | The OOXML container layer both import filters share |
| `grind-xlsx` | `xlsx/` | Excel import |
| `grind-docx` | `docx/` | Word import; writes flat ODF and lets `grind-text` read it |
| `grind-open` | `open/` | What opening a file means in every shell: ODF as it is, anything else imported |
| `grind-print` | `print/` | PDF export and print preview; the only crate with a font stack |
| `grind-spell` | `spell/` | Hunspell dictionaries and the speller |
| `grind-lsp` | `lsp/` | The language server (`grind lsp`) |
| `grind-server` | `server/` | `grind serve`: the page, the store, git history; loopback only |
| `grind-cli` | `cli/` | The `grind` binary |
| `grind-sheet-gtk`, `grind-text-gtk` | `ui_sheet_gtk/`, `ui_text_gtk/` | The GTK shells |
| `grind-tui` | `ui_tui/` | The terminal shell |
| `grind-web`, `grind-web-print` | `ui_web/`, `ui_web_print/` | The browser shell, and its PDF module loaded on first use |
| `grind-win32` | `ui_win32/` | The Windows shell; its portable half tests on Linux |
| `grind-mac` | `ui_mac/` | The macOS shell; its portable half tests on Linux |
| `grind` | `suite/` | The meta-package, no code |

Facts that are easy to get wrong:

- **Positions are 0-based in the core.** `sheet/src/a1.rs` and `text/src/loc.rs` are the only
  places that convert; a shell never does its own index arithmetic.
- **A document's kind is sniffed from its bytes** (`grind_core::kind`), never its name: the
  readers are tolerant and would hand back an empty document rather than an error.
- `Sheet::used_rows`/`used_cols` cover everything a cell can carry (formula, format, style), and
  the writer emits exactly that rectangle; `Sheet::cell_extent` is the narrower one for `A:A`.
- `grind_text::Document::default()` is one empty paragraph; `Document::empty()` is none and is
  for readers only.
- A number format is an ordered sequence of `Part`s, never a format-code string.
- `CharStyle` is direct formatting only: automatic styles are resolved onto runs, named styles
  stay names.

### Outside this repository

[clerk](https://github.com/fwilhe2/clerk), the document organizer, takes `grind-open` as a git
dependency pinned to a release tag, and calls `grind_open::text` to read documents' text. Nothing
is published to crates.io. Public items are still removed rather than deprecated here, but a change
to what clerk calls breaks it when its tag is moved: check its code for callers, and name the change
in the commit message.

## Conventions

- **Issues are files in `issues/`**, not GitHub issues: one Markdown file per issue (CC-BY-4.0
  header; *Problem*, *Proposal*, *To do* with checkboxes), so an agent reads and updates them
  with the code. **Always keep them updated**: the commit that does the work
  ticks its boxes, and the commit that finishes an issue deletes its file (git keeps the history).
  Before every commit, hold the issue's *To do* against the diff; before calling work done, say
  which boxes are still open. Start work by reading `issues/`; `/new-issue` writes a new one,
  `/tidy-issues` holds them all against the code, `/suggest-task` picks what to do next.
- **Release notes are kept as work lands.** A change someone using grind would notice adds a
  line to `CHANGELOG.md`'s `## Unreleased`, under *Breaking changes*, *Changes* or *Fixes*, in
  the same commit: what changes for that person, in their words — no crate names, paths, R-ids
  or internals, one line per change, related lines merged. Refactors, tests and CI get none. A
  release publishes the section as it stands, files it under its version and starts an empty
  one (Releases, above).
- **Every feature and every fix comes with a test** that fails without it, in the same commit; for a
  fix, the bug as reported. `CONTRIBUTING.md`, *A test with every change*, says which test fits. Where
  there can be none, the message has a line `No-Test: <reason>`. Run `scripts/has-test.py` before a
  push: `has-test.yml` holds every commit with a release note to it.
- **The heading of a release note decides the version** (Releases, above), and nothing can check it
  mechanically, so ask of every change before choosing one: did it remove or rename a verb, a flag, a
  JSON field, a setting or a generator function? Does a file, a command or a script that worked
  before now fail or give a different result? Is the fix a behaviour change someone may have
  relied on? A yes on a surface `doc/stability.md` keeps (until it exists, the list in
  `issues/what-1-0-promises.md`) is *Breaking changes*. In doubt it is breaking too, and the line
  says what to do instead.
- **No new terms without asking.** Before adding a dependency, a CI or release tool, an image or
  a download, read its licence and terms. Anything beyond an ordinary open-source licence (an
  EULA, a fee, a licence to accept, a contributor agreement, use restrictions) is named to the
  user and added only with their yes.
- **Every development dependency is in `../system-automation`'s `grind_dev` role**: a package, cargo
  tool, Rust target or download that building, testing, photographing or packaging grind needs is
  added there, for Debian, Ubuntu and Fedora, in the same piece of work, and committed and pushed there.
  A tool installed by hand is a bug in the role. A tool with terms of its own still needs the yes above.
- **Simple, not easy** (`doc/simplicity.md`): a migration ends with the old path deleted; a
  decision two shells hold moves into the core; no cargo feature or setting without someone who
  needs the other answer; no `pub` without an outside caller. `cli/tests/simplicity.rs` holds
  the counts.
- **Comments must earn their place.** Say what the code and its names cannot, and stay true when
  other files change: no milestone tags, no "used to", no status ("not yet", "this build"), no
  descriptions of other shells. A doc comment is one to three lines unless the item really needs
  more; a design argument belongs in `doc/`, linked once.
- **A byte offset is not a character.** `text[a..b]` only for offsets the same function just
  searched for; otherwise `strip_prefix`, `get(..)?`, `floor_char_boundary`
  (`doc/rust-idioms.md` §1). §2 there is the table of newer spellings the tree uses throughout,
  §3 the ones decided against.
- **Clippy's pedantic group is on** (`Cargo.toml`, `[workspace.lints]`). The lints allowed
  under it are the ones the old code is not clean of: that list only shrinks, one lint per
  commit, and new code needs none of it. An exception is an `#[expect]`
  with a `reason`, or an `#[allow]` where it holds only on some platforms or in some builds.
- **Every `unsafe` carries its justification next to it**: a `// SAFETY:` comment on each block,
  `unsafe impl` and objc2 `define_class!`, a `# Safety` section on each `unsafe fn`. Only where a
  platform API demands it: the workspace denies `unsafe_code`, and `ui_win32`, `ui_mac`, one
  function per GTK shell and one in `grind-open` allow it with a `reason`. A safe shape beats a
  justified unsafe one — a checked `RefCell` over a raw pointer, an injected lookup over
  `env::set_var`.
- **`ponytail:` comments** mark deliberate shortcuts with a known ceiling and upgrade path — a
  tracked ledger; read the reason before "fixing" one.
- **`TODO:` comments** are something reported or suspected wrong and not yet reproduced: what is
  checked, what is not, and the suspects. `grep -rn 'TODO:' --include='*.rs'` is the list.

## REUSE / licensing

REUSE compliance is enforced in CI. The licence follows what a file is for (`CONTRIBUTING.md`,
`REUSE.toml`): code **AGPL-3.0-or-later**; prose (`doc/`, the READMEs, `CONTRIBUTING.md`, this
file) **CC-BY-4.0**; what is meant to be copied (`examples/`, `.vscode/`) **MIT**; data and what
`grind init` seeds (fixtures, `cli/templates/`) **CC0-1.0**, declared in `REUSE.toml` rather than
annotated so the documents under test stay unchanged. `sheet/tests/data/kb/**` stays MIT, as
upstream states. A shipped file of ours that is not AGPL goes on `OURS_OTHERWISE` in
`core/tests/third_party.rs`.

```sh
reuse annotate --copyright "Florian Wilhelm <fwilhelm.wgt+github@gmail.com>" \
               --license AGPL-3.0-or-later path/to/file
```

**Never annotate `doc/OpenDocument-v1.4-*` in place** — OASIS specs, redistributed verbatim under
terms that forbid modification; they carry `.license` sidecars. Anything derived from them
carries the OASIS copyright alongside ours.
