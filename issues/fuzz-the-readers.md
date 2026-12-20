<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Hostile input is fuzzed: no reader panics, and a formula reads back as it was written

## Problem

grind opens files from strangers: ODF in both forms, `.xlsx`, `.docx`, Markdown, CSV, `.grind`,
a tape, and whatever is handed to `grind serve`. The readers are meant to be tolerant, so a
damaged file should load or be refused, never crash anything. In a window, a panic loses the
work that was not saved yet.

Each limit that exists today was found one input at a time: the absurd repeat count that
`read_values.rs` now clamps, and the formula parser's `MAX_NESTING` and `MAX_DEPTH`. The loops
only feed documents somebody wrote. Loop E generates formulas, but it compares their values with
LibreOffice's; it does not look for crashes. Nothing generates the input a fixture would not
think of.

cargo-mutants (`issues/adopt-cargo-mutants.md`) answers a different question: which code no test
checks. Fuzzing finds the inputs that break code. The two complement each other
(<https://mutants.rs/vs-fuzzing.html>). Coverage reporting was looked at on the same day and is
not proposed: mutants already shows what it would, and a percentage invites a score to chase.

## Proposal

Part II of `doc/differential-fuzz.md`, which names the first targets and was left for later
because it needs nightly and a dependency of its own. Coverage-guided fuzzing needs no oracle,
only two properties:

1. **No panic, on any bytes.** An error or a refusal is fine.
2. **Stable round trip** where there is one: what is parsed and written again parses to the
   same thing (`parse → serialize → parse`, and `to_display` back).

Targets, in order of what a stranger's file reaches first:

1. The formula pipeline: `grind_sheet::formula::lex`, `parse`, `to_display`, and the
   serializer. Both properties.
2. The ODF readers: `grind_sheet::read_bytes` and `grind_text::read_bytes`, flat and packaged.
   Seeded from `sheet/tests/data/kb/` and the vendored Writer documents.
3. The import filters: `.xlsx` and `.docx`, through `grind-open`.
4. Markdown, CSV import, the tape (`Tape::open_bytes`) and the `.grind` projection.

Decisions:

1. **Where it lives.** A `fuzz/` crate outside the workspace, as `cargo fuzz init` makes it. It
   is not a default member, so `cargo test` and the stable toolchain never see it, and no crate
   gains a dependency.
2. **Where it runs.** By hand, and weekly time-boxed in a workflow beside `mutants.yml`, with
   the corpus cached between runs. A crash goes into the run's summary with its input as an
   artifact. A report, never a gate.
3. **What a finding becomes.** A crashing input is minimised (`cargo fuzz tmin`) and kept as a
   test fixture beside the reader's other tests, so the fix is held on stable without the fuzzer.

## To do

- [ ] `fuzz/` with the formula target, both properties; run locally until it stops finding
      anything new, and each finding fixed with its fixture.
- [ ] The two ODF reader targets, seeded from the vendored documents.
- [ ] The `.xlsx` and `.docx` targets.
- [ ] Markdown, CSV, the tape and `.grind`.
- [ ] The weekly workflow, nightly pinned by date, corpus cached, crashes in the summary.
- [ ] `doc/differential-fuzz.md`'s part II says what is built; `CLAUDE.md` one line under *The
      loops*.
- [ ] REUSE: `fuzz/` is code (AGPL); its corpus is data (CC0, in `REUSE.toml`).

## Caveats

- `cargo-fuzz` wants nightly and libFuzzer; the targets must still build on stable for clippy
  and fmt, or be excluded from both by being outside the workspace.
- A tolerant reader can hide a bug as an empty document: "no panic" does not show that a
  readable file was read. The round-trip properties and the loops cover that, not this.
- A slow input is a finding too: a 1 KB file that takes a minute to open is a denial of service
  for `grind serve`. libFuzzer's `-timeout` reports one.
- The packaged forms are zip files, which a byte-level fuzzer mostly breaks at the CRC. A target
  that zips the fuzzed XML itself reaches further.
