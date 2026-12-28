<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Saving a large sheet takes no longer than opening it

## Problem

Saving a flat sheet of 50,000 rows after an edit takes 1.1 s on CI's machine, where opening it takes 0.25 s
(`doc/speed.md`). It grows with the file and has no single hot spot. A profile (callgrind, 3,000 rows, every
formula's value changed since opening) of `odf::write::write` in `sheet/src/odf/write.rs`:

| Share | What |
|--:|---|
| 32% | `verify`: what was written is read back whole and compared with the document |
| 21% | `envelope::losses_allowing` (`core/src/odf/envelope.rs`): both files are read for every element and attribute, so that nothing the file had is missing |
| 18% | `content`: the document's own XML |
| 15% | `patched_table`: rows of the original split and joined with the new cells |
| the rest | taking the flat form apart and putting it together again (`forms::split`, `forms::convert`), checking the envelope |

More than half is checking, which is what keeps saving from making a file worse (`CLAUDE.md`, Architecture 7).

## Proposal

Read the written file once instead of several times: `verify` and `losses_allowing` each go through it with their own
reader. Then see whether the checks can start from what the splice left untouched, which is the file's own bytes.

Decision: whether a check may skip a part because the writer copied it, or must go on reading the result with no
trust in the writer. The second is worth more than the time it takes unless a save is long enough to wait for.

## To do

- [ ] Measure a save of the same sheet after a single edit, which is the common one; the figures above are the worst case.
- [ ] One pass over the written file for both checks.
- [ ] Decide what a check may skip.
- [ ] A lower limit in `print/examples/speed.rs`, new figures in `doc/speed.md`, a line in `CHANGELOG.md`.

## Caveats

- `sheet/tests/never_worse.rs` and its `REFUSED` list stay as they are: a faster save that loses something is no gain.
- The browser saves with the same code on the thread that draws.
