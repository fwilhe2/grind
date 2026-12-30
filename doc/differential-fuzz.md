<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Loop E — the generated differential

The plan for checking our function implementations against LibreOffice on inputs **nobody
wrote a fixture for**, and the document that holds it to the rules. Normative for this work
the way `doc/sheet-shell.md` is for phase 9.

## What it adds that loop B does not

Loop B recalculates LibreOffice's own `functions/` corpus and compares against the cached
values in it — 52213 formula cells, categorised by function, already written by people who
knew what to test. It is the best conformance corpus available and it has one shape of blind
spot: **it only contains the arguments somebody thought to write down.** `LEFT("abc"; -1)`,
`SUM` over a range holding an error, `MID` with a fractional start, a date function at the
1900 boundary, text-that-looks-like-a-number where a number is wanted — §6.3's coercion
rules are exactly where our implementation and LO's can differ silently, and exactly where a
hand-written fixture is least likely to go.

Loop E generates those arguments instead of waiting for them: formulas built from the
catalog's own signatures, filled from a pool of deliberately awkward values, evaluated by us
and by LibreOffice, compared cell for cell.

## Two measured facts the design rests on

Both established by probing `soffice` directly, not by reading anything:

1. **A formula cell shipped with no cached value comes back computed.** LibreOffice does not
   recalculate on load in general — that is a setting, and loop C depends on it *not*
   happening — but a `table:formula` cell carrying no `office:value` has nothing to load, so
   the conversion produces LO's own answer. That is the oracle: write formulas with no
   values, convert, read the values back.
2. **An error's identity survives only in its display text.** `=1/0` returns as
   `office:value-type="string" office:string-value="" calcext:value-type="error"` with
   `<text:p>#DIV/0!</text:p>` — the value attribute is empty and the name is in the
   paragraph, which the reader already keeps (`sheet/src/odf/read.rs`, the `cached_error`
   branch). Some errors come back as LO's internal code instead (`Err:502`), which §5.12 does
   not name, so any error agrees with those — loop B's rule, unchanged. An `=ERROR.TYPE(f)`
   companion cell was planned to recover the kind and is **not** needed: it doubles the
   document for a name the paragraph already carries.

   One thing this rests on, learned the hard way: the `of:` namespace must be declared in the
   emitted file. Without it LibreOffice reads `of:=1/0` as an unprefixed formula and writes
   back `of:=of:=1/0`, every cell `Err:510`.

## Why not a fuzzer

`cargo-fuzz`/AFL are coverage-guided: they need a feedback signal per input, cheaply. The
oracle here is a 400 MB office suite whose startup dominates everything, and there is no
coverage signal from it at all — so what pays is not a mutation loop but a **seeded grammar
generator** plus batching: thousands of formulas in one document, one `soffice` invocation.
Deterministic from `GRIND_FUZZ_SEED`, so a disagreement replays exactly.

Coverage-guided fuzzing *is* the right tool for a different target, and it needs no oracle at
all: the lexer/parser/serializer, where the property is "never panics, and
`parse → serialize → parse` is stable". That is part II below.

## Clean room

Unchanged, and this is oracle use, which `CONTRIBUTING.md` already permits: LibreOffice is
run as a program and its *output* is compared. No LO source is read for this, and nothing
learned from a disagreement reaches code without going through `doc/ods-format.md` first,
cited. A mismatch is not automatically our bug — LO has its own — so each one is triaged into
either a fix or a documented divergence.

## The design

**One document per run.** Layout, on a single sheet:

- Rows 1–8, columns A–F: the **data block** — the values the generated formulas point at.
  Numbers, negatives, zero, a huge magnitude, text, text that looks like a number, a logical,
  a date serial, an error, and *empty cells*, which are their own semantics in §6.3 and the
  single most common source of divergence.
- Row 12 down: one generated formula per row, in column A.

Both sides then read **the same file**: we read it and evaluate with `Engine`, LibreOffice
converts it and we read the values out of its output. Nothing is written by our writer, so a
writer bug cannot show up here as an evaluator bug — the harness emits the flat XML itself,
which is a template of about forty lines.

**The generator** walks `funcs::catalog()` and reads each entry's `signature` — the spec's own
`Syntax:` line, already in the binary — for the argument count and each argument's type word
(`Number`, `Text`, `Logical`, `Reference`, `NumberSequence`, `Any`, …). Optional arguments are
the `[ ; … ]` groups; a repeated one is `}+`. Each argument is then drawn from the pool for
its type, which is where the awkwardness lives: `-1`, `0`, `""`, `"12"`, `1e308`, a reference
into the data block, a range spanning empty and text cells.

**Determinism** is a SplitMix64 in the harness — twenty lines, no new dependency for what a
`u64` and two shifts do. **Each function draws six formulas from a generator of its own**, seeded
by the run's seed and its name: a function added to the catalog adds its six and changes no other
function's. (Until 2026-11-22 one generator walked the catalog round-robin for 1000 formulas, so
every function added reshuffled every other function's formulas and the floor measured a
different sample each time.)

## What is excluded, and why

Named classes, the way loop B names its exclusions — not a tolerance:

- **Volatile functions** — `RAND`, `RANDBETWEEN`, `NOW`, `TODAY`. Not a function of the
  document, so no two evaluators can agree by construction. Loop B excludes the same two it
  meets.
- **Locale-dependent output** — `TEXT` with a format code renders through LO's *session*
  locale, which is the developer's desktop rather than a property of the document: on this
  machine `=TEXT(1/3;"0.00000000000000000E+00")` came back as
  `333.333.333.333.333.000E-18`. The run pins a private `UserInstallation` profile (loop C
  already does, for the profile lock) and the harness excludes format-code arguments until a
  locale can be pinned as deliberately as the profile is.

## Pinning LibreOffice

`FLOOR` is a fact about one specific `soffice` binary, not about the code: a LibreOffice
point release can move a borderline formula (a stats function dividing by a hole-sized
denominator, say) by exactly one, and the test has no way to tell that apart from a
regression. So the oracle is pinned rather than left to whatever a machine has installed.

**The pin.** `ci/libreoffice-image` holds one line: a container image referenced by digest,
currently `ghcr.io/fwilhe2/libreoffice@sha256:d0833cd0…` (LibreOffice 26.8.3.1 on Debian 13,
Calc **and** Writer, with the Liberation 2 fonts and OpenSymbol and no others). The fonts are part
of the oracle: a column's width and a line's breaks follow them (`doc/xlsx-format.md` §4.5,
`doc/odt-format.md` §5c).
A digest is the strongest pin available — it names bytes, not a version string whose
contents a distribution can rebuild underneath it — and, unlike the Ubuntu package version
this used to be, it means the same binary answers on a laptop, in CI, and on any OS with
Docker.

**How the pin reaches the tests.** Not through the Rust: `scripts/soffice-docker/soffice` is
a shim that runs the pinned image, and anything with that directory first on `PATH` gets the
pinned `soffice` from the plain `Command::new("soffice")` the tests already use. The shim passes
`--security-opt label=disable`, because on an SELinux-enforcing host (Fedora, RHEL) a container
may read the bind mount below but not write to it, so `soffice` cannot create its own
`UserInstallation` profile and every loop C and loop E test fails for a reason unconnected to
the code. The
container sees the host's temp directory at the same path, which is where every input is
staged and every output collected, and nothing else — a converter that could reach the
repository would be a worse oracle, not a better one. `.github/workflows/ci.yml`'s
`oracle` and `corpus` jobs pull the image and prepend that directory; the build
itself stays on the runner, so the usual cargo caching still applies.

**Running it locally, at the same pin.** `scripts/soffice-tests.sh` does the pull and the
`PATH` prepend and then runs the soffice-backed tests, so a disagreement between "works for
me" and a red CI run is reproducible rather than argued about:

```sh
scripts/soffice-tests.sh                               # loop C (out) + loop E
scripts/soffice-tests.sh --test loop_e -- --nocapture  # one test, extra args passed through
```

Without Docker, loop E still runs against whatever `soffice` is on `PATH` — useful for
iterating on the generator or the parser, not for reading `FLOOR` as a verdict, since a
local LibreOffice can legitimately disagree with the pin by one or two formulas.

**The pin serves both applications, and did not always.** The first image was Calc-only: its
`share/registry/` held `calc.xcd` and no `writer.xcd`, so it imported a `.fodt` *as a
spreadsheet* and had no `fodt` export filter, and `grind-text`'s loop C could not use it
(`doc/odt-format.md` §5b). Rather than drop the pin or hard-code a skip, `oracle_ready` in
`text/tests/roundtrip.rs` probed the capability by converting a one-paragraph document and
skipped with a notice when nothing came out. The image was then rebuilt with Writer in it —
`sha256:adb88646…`, same LibreOffice 26.2.5.2 on the same Debian 13 — and **loop C for text
started gating CI with no file changed**, which is what detecting a capability buys over
hard-coding a skip. The probe stays for the developer whose own `soffice` has no Writer.

That bump was run through the four steps below, and it is the worked example of why step 3
exists: nothing about Calc was meant to change, and loop E was re-read anyway. It came back at
**913, unchanged to the formula**, so `FLOOR` did not move — which is the evidence that the
rebuild added Writer and disturbed nothing else, and is not something anyone could have
asserted without running it.

**Upgrading the pin, safely.** An image bump is a deliberate, reviewable change, not
something that happens by CI drifting under it:

1. `docker pull ghcr.io/fwilhe2/libreoffice:latest`, take the digest it prints, and write
   the full `name@sha256:…` into `ci/libreoffice-image`. A tag is not a pin; only the digest
   goes in the file.
2. Run `scripts/soffice-tests.sh` locally — it now uses the *new* pin — and note where
   loop C and loop E's scoreboard land.
3. If loop E's `matched` count changed, update `FLOOR` in `sheet/tests/loop_e.rs` and the
   figure in this document's "The first run" section together with the image bump, in the
   same commit. A `FLOOR` change with no image bump beside it is a regression, not routine
   maintenance — that is the whole point of pinning.
4. Push and let the `roundtrip`/`loop_e`/`corpus` CI jobs confirm the same numbers away from
   this machine before merging.

## The ceiling, named

LibreOffice writes doubles at **15 significant digits**, so this loop cannot compare tighter
than loop C's rule and never will — ULP-level divergence is invisible to it, permanently.
That is a property of the oracle's serialiser, not a loosening we chose, and it is the same
one already written down in `doc/ods-format.md` §3.4.

## What is not built

* **Triage.** Each disagreement either fixed or written into `doc/ods-format.md` as a divergence,
  LibreOffice's behaviour cited by probe, until `wrong` reaches zero and `FLOOR` is the run's
  total. The classes are below.
* **Nesting.** Arguments that are themselves generated calls, one level deep — where an error
  propagates through, which is §4.6 territory.

## The first run, and its disagreements

Seed `0x5EED`, 1000 formulas, on the pinned image: **913 match, 87 disagree**, which is
`FLOOR` in `sheet/tests/loop_e.rs`. (It was 911 against the Ubuntu 24.04 package this used to
pin — a borderline `AVERAGEIF`/`NPV`/`SUMIF` case moves by exactly one across a point
release, which is why the pin is a digest and why the number is only meaningful beside one.
Since the pin is now an image rather than a distribution package, a local run and a CI run
are the same binary and should print the same figure.) The disagreements are not yet
triaged, and they are not evenly spread — the recurring classes:

- **A logical cell used as text.** `TRIM([.C2])` on a `office:value-type="boolean"` cell is
  `"1"` in LO and `"TRUE"` here; `LOWER`, `REPT`, `SUBSTITUTE`, `MID` all repeat it. This is a
  *reader* question before it is an evaluator one — LO holds a boolean cell as the number 1
  and only the format says otherwise — so it belongs in `doc/ods-format.md` first.
- **A logical inside a numeric range.** `MAX([.C2:.C8])` is 1 in LO and 0 here, `COUNT` over
  the same range counts them; §6.3's rule for logicals *in a reference* is the section to read.
- **Empty and error cells in the statistical family.** `STDEV`, `VAR`, `AVERAGE` and `NPV`
  over ranges spanning a hole disagree on the denominator.
- **Genuine numeric drift.** `FV` at a rate of `1e-15` differs in the 15th digit — that is the
  ceiling above, not a bug.

Since 2026-11-22 the sample is six formulas per function — 1134 for that day's catalog — and
the floor is **1030** of them on the pinned image. The functions added that day brought no new
class either: their disagreements are the logical-in-a-range class above (the dotted statistics,
`CONCAT`, `TEXTJOIN`, the paired statistics over the boolean column) and two decisions written
in `doc/ods-format.md` §4.1 (`ISEVEN` of an empty cell, a `CHAR` above 127).

On 2026-11-27 Excel 2010's renamed statistics and roundings and the normal distribution took the
sample to 1266, and the floor to **1151**. Again no new class: `MODE.SNGL`, `RANK.AVG` and the
percentile pair over the boolean column, and `NORM.INV` and `NORM.S.INV` answering `#NUM!` where
the oracle says `#VALUE!` — the decision `LEGACY.NORMSINV` already records.

The same day the date differences, the number conversions and the rest of that batch took it to
1452, and the floor to **1327**; `RAND` and `RANDBETWEEN` join `NOW` and `TODAY` as volatile.
No new class: an empty cell read as 0 by the conversions where §6.19 wants a digit, and errors
reported in another order.

On 2026-12-24 the pin moved from 26.2.5.2 to 26.8.3.1, with the sample at 1500 formulas: **1375**
match on both images, and the 125 that do not are the same formulas with the same answers, so the
move changed nothing here. The floor went from 1327 to 1375 for the functions added since it was
last read, not for the image.

The classic band that moved in on 2026-10-12 (`doc/small-group.md`'s second half) changed what
a seed generates, since the catalog is what the generator walks, and added **no new class**:
the same seed against LibreOffice 26.8 is 917 of 1000. What its 26 functions disagree about is
the logical-in-a-range class above (`MEDIAN`, `SMALL`, `RANK`, `SUMIFS`, `COUNTIFS` over the
boolean column), §6.3.14's `"TRUE"` in `CONCATENATE` (a decision, `doc/ods-format.md` §4.1),
and degenerate parameters — a rate of −1, a negative `Nper`, a logical as `WORKDAY`'s offset.

## Running it

```sh
cargo test -p grind-sheet --test loop_e                       # needs soffice; skips with a notice without it
GRIND_LOOP_E_DUMP=1 cargo test -p grind-sheet --test loop_e -- --nocapture   # print every disagreement
GRIND_FUZZ_SEED=12345 GRIND_LOOP_E_PER_FUNCTION=30 cargo test -p grind-sheet --test loop_e
```

# Part II — coverage-guided fuzzing

Hostile input, with no oracle: `fuzz/` holds libFuzzer targets (`cargo fuzz`) for what a stranger's
file reaches first, each held to two properties — **no panic on any bytes**, and **a stable round
trip** where there is one. An error or a refusal is a fine answer; a crash or a slow input is a
finding.

| Target | Input | Property |
|---|---|---|
| `formula` | any text | `lex`, `parse`, `to_display`, `from_display` and `pretty` never panic; what parses prints canonically and reads back as the same tree, and so do its display form and its laid-out form |
| `sheet_document`, `text_document` | any bytes, as a file | what reads is written flat, packaged and as a projection, and each reads again |
| `sheet_content`, `text_content` | a `content.xml`, packaged by the target | the same: a fuzzer changing a package's own bytes mostly breaks its checksums, so the target zips the XML |
| `xlsx`, `docx` | a workbook's or a Word document's main parts, NUL between them, zipped by the target | an import through `grind-open` is flat ODF that reads |
| `csv` | any bytes, named `.csv` | the same |
| `markdown` | any bytes, named `.md` | what opens is written flat and reads back |
| `sheet_projection`, `text_projection` | a projection's lines, after the one naming its kind | what reads is written in one spelling, which reads and is written the same |
| `evaluate` | a formula, in a cell beside a dozen others | it is computed or refused; no panic, and no answer that never comes |
| `html` | HTML from a clipboard | the table in it is entered into a sheet, or refused |
| `metafile` | a WMF or EMF, as a picture in a document | its page is drawn |
| `tape` | lines typed into a tape | a tape that saves opens again with as many lines |

The document targets also reach the projection (`.grind`), which `read_bytes` sniffs, seeded
from the repository's own. Deliberately outside the
workspace: the crate wants nightly (pinned by date in `fuzz/rust-toolchain.toml`) and libFuzzer, so
`cargo test` and the stable toolchain never see it and no crate of the suite gains a dependency.
The pin moves weekly: `fuzz.yml`'s first job runs `fuzz/update-nightly.sh`, which pins the newest
nightly of the past week that builds every target and commits it to main, and a week with none
leaves the pin and fuzzes on it. By hand, the same script does it.

**The properties live with the tests**, not with the fuzzer: `sheet/tests/fuzz/mod.rs`,
`text/tests/fuzz/mod.rs`, `open/tests/fuzz/mod.rs` and `print/tests/fuzz/mod.rs`, which the
targets include by path. A finding is minimised
(`cargo fuzz tmin`) and kept as a file in `<crate>/tests/data/fuzz/<target>/`, and
`fuzz_findings.rs` holds every one of them to its target's property on stable, so the fix is kept
without nightly. A tolerant reader can hide a bug as an empty document; "no panic" does not show a
readable file was read, which is the loops' work, not this.

**What the first runs found** (2026-12-21), each fixed with its fixture:

- The display printer quoted a sheet name only when it held `].#$'` or a space, but display form
  reads an unquoted sheet name only as an identifier: `'}'.A1` came back unreadable.
- A name or a number as an operand of `:` (`=1:2`, `=[.A1]:T`) printed bare in display form,
  where it reads as rows or a column; and a name spelled `TRUE` printed bare, which display form
  reads as the call. Inside an inline array a bare `TRUE` stays itself, as display form reads it.
- A lone row or column with no sheet (`[.5]`, `[.B]`, which a hand-edited file can hold) printed
  bare in display form, where it reads as a number or a name; it keeps its brackets.
- A sign or a `%` was bracketed by its parent's precedence, but the parser gives a sign everything
  after it that binds tighter and a `%` everything before it: `=[.A1]!-[.B2]` and `=[.A1]%:[.B2]`
  printed with brackets that read back as an extra node.
- The printer wrote a constant through `format_number`, the fifteen significant digits a value
  shows, so `=666666666666666666666` saved as a different number. A constant is now the shortest
  text that reads back as the same double, which `doc/ods-format.md` §3.4 already called correct.
- The lexer took a `$` for a column's marker with no column after it, so `[.$1:.$3]`, an
  absolute row alone, read back relative. `Column ::= '$'? [A-Z]+`: such a `$` is the row's.
- A tape line of dollars times dollars (`price * 9 usd`) saves as a plain number, and the tape
  read back from the file found no currency to put on the `9`: it tried one only where the saved
  format was a currency. Where the format is plain it now tries the currency the line comes to,
  then the tape's others, then any: `9% / 2 eur` saves with no trace of the euro at all.
- **A slow input**, a timeout: a tape line `b:#22222222` took 14 s under the sanitizer, 250 ms in a
  release build. The tape walked every line the range named, and so did the evaluator for a
  sheet's `SUM([.B2:.B22222222])` (1.5 s, 0.9 s for a million rows) and the dependency index for
  each formula reading one. Now a tape range stops at the tape's end; a number sequence
  (`Engine::numbers_in`) stops at `Sheet::cell_extent`, past which every cell is empty and skipped;
  and the index keeps an area of more than 4,096 cells whole instead of one entry per cell.
  `cell_extent` itself now counts an array formula's span, which a whole-column `SUM` had missed.
- **A slow layout**: a 2 KB chain of comparisons took 90 ms to lay out over lines (`pretty`),
  10 s under the sanitizer. Each level of a left-deep chain was printed flat to see whether it
  fit, and printing starts at the innermost operand. Now a flat try stops at the width, and a
  chain is tried flat only when its left operand fit: 0.6 ms.
- The projection wrote a property's value without escaping the code points KDL forbids, so a
  control character in a formula or a style name saved a `.grind` that did not open.
- KDL also ends a quoted string at the newlines other than `\n` and `\r` — U+0085, U+2028,
  U+2029, a vertical tab, a form feed — which the projection wrote raw; found by the first run in CI.

**What the readers added on 2026-12-26 found**, before their first run in CI, by mutating the same
seeds on stable for a few minutes each. HTML had nothing in three million inputs.

- **Evaluation**: a number past `i64` overflowed in a dozen functions (`INDIRECT`, `OFFSET`, `FIXED`,
  `VLOOKUP`, `WORKDAY`, `DAYS360`, …), and a count of billions was counted out: `FACT(2147483648)`
  took 46 s, `BASE(2;2;1E18)` ended the program asking for memory. An argument read as a whole
  number is now kept to ±2^60 and a day to the calendar's years (`YEARS`), a product stops once it
  is infinite, and a text `BASE` or `REPT` makes is at most a million characters.
- **The text projection** wrote a column narrower than a hundredth of a percent as `0`, which does
  not read.
- **Metafiles**: `RestoreDC` counted down two billion saves one at a time, and a coordinate a
  billion units out panicked in tiny-skia. The second is any SVG's, so what is too far out is found
  before it is drawn (`doc/pdf-export.md`).

**What is slow and not ours**: the `kdl` crate reads a `.grind` at about 0.6 MB/s, linearly
(6.7.1, the newest: nine tenths of a read are its parser). A 47 KB file of garbage took 10 s under
the sanitizer, and a valid 943 KB projection of 20,000 rows takes 1.6 s. The document targets
report such a file as a slow unit; it is not kept as a finding.

```sh
fuzz/run.sh 600                        # seed, build once, every target for ten minutes, side by side
fuzz/run.sh 60 formula                 # one target
cd fuzz && cargo fuzz tmin formula artifacts/formula/crash-…   # minimise a finding
cargo test -p grind-sheet -p grind-text -p grind-print --test fuzz_findings     # the findings, on stable
```

`fuzz/seed.py` adds to each corpus what the repository vendors — its documents, every
`table:formula` in them, the workbooks' and Word documents' parts, its Markdown and CSV — and never
removes a file, so a grown corpus keeps what it found. The tape's and the HTML's seeds are written
into it, and the metafiles are those `print/tests/data/metafile/drawn.txt` describes.

# Part III — proofs

Tests try the inputs somebody wrote and fuzzing those a generator reaches. For the integers under
dates, addresses and moving references a mistake is silent, a wrong date or a reference to the wrong
cell, and a property is short enough to prove for every input:
[Kani](https://github.com/model-checking/kani), a bounded model checker, runs ordinary Rust that
asserts, under `#[cfg(kani)] mod proofs` in the file it proves.

| Proved | For |
|---|---|
| A date's serial number never overflows, `None` where there is none | any year, month and day an `i64` holds |
| A day is the date it names, there and back | every day from 1583 to 9999 (§7.4 "Year 1583") |
| A two-digit year falls in the hundred years from `HOST-NULL-YEAR`, ending in its digits | any year, any null year from 0 to 9999 |
| A column's letters name that column | every column |
| A filled reference: an absolute end stays, a relative one moves by exactly the distance or is `#REF!`, and moving back undoes it | every row, every distance a sheet has |
| What a function works out is a finite number, never a negative zero, or `#NUM!` | every number there is |
| Lines inserted and deleted again leave a cell and a range where they were, and a range stays in order and on the sheet | every place and count, rows and columns |

```sh
cargo install --locked kani-verifier && cargo kani setup    # once: a toolchain of its own, 460 MB in ~/.kani
scripts/proofs.sh                                           # all of them, four minutes; or name some
```

Weekly in `proofs.yml`, a report like the mutants' and never a gate: a proof that no longer holds
comes with the input that breaks it. Each harness names its bounds with `kani::assume`, and says
nothing beyond them. What it cannot do in minutes is left out: strings of any length, iterators,
division over all of `i64` (a million years of dates gave no answer), and arithmetic on floats that
goes through `%`, `log10` or `powi`: Kani takes any number at all for what they give, so that `MOD` lies
between zero and its divisor, and that `A1=B1` whenever `A1-B1` is 0, came back after three minutes each
with counterexamples that are none (tried 2026-12-30). Those are held to exact fractions instead
(`sheet/src/properties/arithmetic.rs`, `doc/arithmetic.md`). Verus, Creusot, Prusti and Aeneas
prove more, for specifications written into the code or in a second language; a refactor would then
redo its proofs, which is the opposite of `doc/simplicity.md`.
