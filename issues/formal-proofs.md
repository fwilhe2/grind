<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Small pure functions in the core are proved for every input in their range

## Problem

Tests check the inputs somebody wrote, fuzzing (`doc/differential-fuzz.md` part II) the inputs a
generator reaches, and cargo-mutants (`issues/adopt-cargo-mutants.md`) whether a test would notice
a change. None of them says a property holds for *every* input. For the integer arithmetic under
dates, addresses and moving references, that is both cheap to state and cheap to prove, and a
mistake there is silent: it answers with a wrong date or moves a reference to the wrong cell.

A trial on 2026-12-20 with [Kani](https://github.com/model-checking/kani) 0.68.0, a bounded model
checker, over copies of `sheet/src/formula/date.rs` and `core/src/utf16.rs`:

| Property | Result |
|---|---|
| `serial` never overflows, for any `i64` | fails in 3 s: ten overflow paths, one of them `=EDATE(1;1E18)`, a panic in a debug build (`issues/date-overflow.md`) |
| `civil_from_days` then `days_from_civil` is the identity, every day from 1583 to 9999 | proved in 61 s |
| the same over a million years either side | no answer in 5 minutes |
| `byte_of(units_before(b)) == b` on three-character strings | no answer in 2 minutes |

So it finds overflows and panics in integer code at once, and proves properties over the range
the spec cares about (§7.4 "Year 1583", year 9999). Strings, iterators and wide 64-bit division
are where it stops answering.

## Proposal

Kani harnesses beside the code they prove, for a short list of small pure functions, run weekly as
a report.

Targets, chosen because their properties are short and their state is integers:

1. **Dates** (`sheet/src/formula/date.rs`): the round trip over 1583..=9999, `serial`'s overflow
   once `issues/date-overflow.md` bounds it, `expand_year` stays within its century.
2. **Moving references** (`sheet/src/formula/shift.rs`): an absolute axis never moves, a shifted
   axis stays on the sheet or becomes `#REF!`, shifting by `d` then `-d` is the identity where
   both fit.
3. **Addresses** (`sheet/src/a1.rs`): a column index formats to letters that parse back to it,
   for every column up to `MAX_COLS`.
4. **Inserting and deleting rows** (`doc/insert-rows.md`): inserting `n` rows at `r` and deleting
   them again leaves every reference as it was.

Decisions:

1. **Kani, nothing else.** Verus, Creusot, Prusti and Aeneas prove more, but each needs
   specifications written into the code or a second language (Lean, F*), and a refactor then
   needs its proofs redone. That is the opposite of `doc/simplicity.md`, and the loops already
   hold "correct" against LibreOffice better than a specification we write ourselves would. A
   Kani harness is ordinary Rust that asserts.
2. **Where harnesses live.** A `#[cfg(kani)] mod proofs` in the file they prove, so a private
   function needs no `pub`. Stable `cargo build`, `cargo test` and clippy never compile them; the
   workspace's `unexpected_cfgs` lint learns `cfg(kani)`.
3. **Bounds are part of each harness.** Every `kani::any()` is narrowed by `kani::assume` to the
   range the spec names, and the harness's doc comment says which. No unbounded proof over
   division.
4. **Where it runs.** By hand, and weekly in a workflow beside `mutants.yml`, with Kani's pinned
   nightly, a time limit per harness and a memory limit on the job. A failure goes into the run's
   summary with Kani's counterexample. A report, never a gate, as mutants and fuzzing are.

## To do

- [ ] Build `grind-sheet` under `cargo kani` with one harness, under a memory cap, and record what
      it costs (the trial built copies of the functions, not the crate with its dependencies).
- [ ] `cfg(kani)` in `[workspace.lints]`' `unexpected_cfgs`.
- [ ] The date harnesses, the overflow one after `issues/date-overflow.md` is fixed.
- [ ] The `shift.rs` and `a1.rs` harnesses.
- [ ] The insert-then-delete harness, if the row-moving code can be reached without a whole
      `Document`; otherwise say so here and drop it.
- [ ] The weekly workflow: Kani's version pinned, each harness under `timeout` and the job under a
      memory limit, failures in the summary.
- [ ] A section in `doc/differential-fuzz.md` beside fuzzing, and one line under *The loops* in
      `CLAUDE.md`.

## Caveats

- **Memory.** CBMC's use grows with the arithmetic, not with the code's length: three harnesses
  started at once ran a 16 GB machine out of memory during the trial. Run one harness at a time,
  each under a cap (`systemd-run --user --scope -p MemoryMax=4G`, `timeout`).
- **Toolchain.** Kani ships its own pinned nightly (485 MB under `~/.kani`); `cargo install
  kani-verifier` then `cargo kani setup`. Nothing in the workspace depends on it.
- **A proof is only as wide as its bounds.** "Proved for 1583..=9999" says nothing about a serial
  read from a file outside that range; `ymd`'s saturation is what holds there.
- **Floats are out of scope.** Number formats, rounding and the engine's `f64` arithmetic stay
  with the loops, which compare against LibreOffice; a proof of our own reading of the spec would
  not say whether that reading is LibreOffice's.
- Decided against while writing this: [bolero](https://github.com/camshaft/bolero), which runs one
  harness as both a fuzz target and a Kani proof. It would add a dependency to every crate it
  touches, and the fuzz targets and the proofs want different inputs (bytes against bounded
  integers).
