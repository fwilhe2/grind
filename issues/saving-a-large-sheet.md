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

After a single edit, which is the common save, reading back and counting were about 80% of it.

## Proposal

Read each file once instead of several times, and do the two independent checks at the same time.

Decided: a check does not skip a part because the writer copied it. A save now takes little longer than opening the
file, and the check is worth more than what is left to gain (`doc/speed.md` §3).

## To do

- [x] Measure a save of the same sheet after a single edit, which is the common one; the figures above are the worst case.
- [x] One pass over each file for well-formedness and for what is in it, beside reading the result back.
- [x] Decide what a check may skip: nothing.
- [ ] A lower limit in `print/examples/speed.rs` and new figures in `doc/speed.md`, from CI's machine.

## Caveats

- `sheet/tests/never_worse.rs` and its `REFUSED` list stay as they are: a faster save that loses something is no gain.
- The browser saves with the same code on the thread that draws.
