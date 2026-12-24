<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The oracle is LibreOffice 26.8, and every loop agrees with it

## Problem

The loops are checked against a pinned LibreOffice image (`ci/libreoffice-image`), held on
purpose at 26.2.5.2 (`doc/differential-fuzz.md`, *The pin*, efef345b). The image's `latest`
(`ghcr.io/fwilhe2/libreoffice@sha256:d0833cd0…`, built 2026-12-19) has LibreOffice 26.8.3.1 and
the Liberation 2 fonts. Each month the oracle stays behind, grind is held to a LibreOffice its
users no longer run.

Run against a local 26.8.3.1, `xlsx/tests/loop_d.rs` finds 21 disagreements, of two kinds:

- **Column widths.** `geometry/columns.xlsx` and `geometry/outlines.xlsx`: the oracle's widths
  are about 1.16 times ours, where the divergence *the oracle measures a column in the font it
  substituted* (`loop_d.rs:297`, `doc/xlsx-format.md` §4.5) expects 4/3, which came from DejaVu
  Sans' digit. The divergence now matches no cell, and the test says so.
- **Sheet names.** `document/sheets.xlsx`: sheets `Sheet9` and `Sheet10` are only in the
  oracle's. Where 26.2 dropped a sheet whose name it does not allow (`loop_d.rs:352`), 26.8
  seems to keep it under a name of its own.

The local LibreOffice is not the image: its fonts differ, so these numbers say what changed, not
what the image will answer. Loop C (sheet and text), loop E and `docx/tests/loop_d.rs` have not
been run against 26.8 yet.

## Verdicts

2026-12-24, the same test binaries against each image, both by digest. No LibreOffice checkout, so
loop C's "back" half and the corpus halves of the others are left to CI's `corpus` job.

| Loop | 26.2.5.2 | 26.8.3.1 |
|---|---|---|
| C, sheets | passes | passes |
| C, text | passes | passes |
| E | 1375 of 1500 match | 1375 of 1500, the same 125 disagreements word for word |
| D, `.xlsx` | passes, 118 named divergences | **23 disagreements**, below |
| D, `.docx`, the vendored documents | passes | passes |
| `answers`, `calc` (sheet), `freeze` (`.xlsx`) | pass | pass |

`answers` never reached a pinned image before: it staged its files under `target/`, which the shim
does not mount. The two runs above had it mounted by hand.

Loop D's 23 are three constructs, each measured, none of them the import's mistake:

- 18 column widths, 1.257 times ours: the digit of Liberation Mono, which the new image
  substitutes for Calibri (`doc/xlsx-format.md` §4.5).
- 3 indents, 2.64 times ours: three spaces of the same font (§4.14).
- 2 sheets, `Has[Brackets]` and `Has/Slash`, kept as `Sheet9` and `Sheet10` (§7.1).

## Proposal

Move the pin by *Upgrading the pin, safely* in `doc/differential-fuzz.md`. Every changed
behaviour is measured in the image and cited before any test or code changes (constraint 1:
facts first, unmeasured is `UNVERIFIED`).

Decisions, taken per finding:

1. **Divergence or fix.** A difference in how the oracle lays out or names things is a
   divergence: rewrite it to what 26.8 does, with its measurement. A difference that shows
   grind's import was wrong is fixed in the import, not described.
2. **Nothing kept "in case".** A divergence that matches nothing under 26.8 is deleted. The
   loops report one that matches nothing, which keeps this honest.

## To do

- [x] `scripts/soffice-tests.sh` at the new digest, plus `xlsx`'s and `docx`'s loop D: list each
      loop's verdict (C for sheets and text, D for both imports, E's `matched` count) in this
      issue.
- [x] Measure in the image: the font the oracle measures a column's digit in, and its width; what
      it does with a sheet name it does not allow. `doc/xlsx-format.md` §4.5 and the sheet-name
      fact updated, with the version.
- [ ] `xlsx/tests/loop_d.rs`: the two divergences rewritten or deleted, by decision 1.
- [ ] Whatever the first step found in the other loops, each the same way.
- [ ] `ci/libreoffice-image` to the new digest, with loop E's `FLOOR` re-read and the figure in
      `doc/differential-fuzz.md`, in one commit (step 3 of the procedure). A lower `FLOOR` is a
      regression to explain, not a number to take.
- [ ] `doc/differential-fuzz.md`'s *The pin* says 26.8.3.1, and the hold note goes. The
      26.2.5.2 measurements in `doc/xlsx-format.md`, `doc/odt-format.md` and
      `doc/chart-format.md` stay as dated facts unless 26.8 answers differently.
- [ ] CI's `oracle` and `corpus` jobs green on the new pin.

## Caveats

- The image's fonts are part of the oracle: widths and line breaks follow them. A later image
  rebuild with other fonts is a pin move too, even on the same LibreOffice.
- Out of scope: loops A and B's LibreOffice source checkout, and the system `soffice` a developer
  happens to have. `scripts/soffice-tests.sh` is the way to match CI.
- If 26.8 changes a computed value rather than a layout (loop E, loop C's values), that is a
  semantics question for `doc/ods-format.md` first, not a divergence to add.
