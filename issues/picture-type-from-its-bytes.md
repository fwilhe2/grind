<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A picture's type comes from its bytes everywhere

## Problem

`grind_text::picture::mime` reads what a picture is from its first bytes and answers nothing for a file that
is no picture. The Mac, the terminal and the browser ask it and refuse such a file. The others do not:

- **Windows** goes by the file's extension, and anything unknown is a PNG (`mime_of`,
  `ui_win32/src/image.rs`). A dropped SVG is recognised by its bytes (`grind_open::dropped`) and then stored
  as `image/png`.
- **The command line** goes by the extension (`sniff_image_mime`, `cli/src/text.rs`). `grind text image`
  stores a JSON file named `.png` as a PNG, and an SVG named `.dat` as `application/octet-stream`.
- **GTK** asks GIO, and what is no picture becomes a PNG (`image_mime`, `ui_text_gtk/src/main.rs`).

A picture stored under the wrong type may not show in another program.

## Proposal

All six ask `picture::mime` and refuse what it does not know, in one sentence from the core.

Decision: **`--mime` still wins** on the command line, for a format grind does not recognise.

## To do

- [ ] The sentence in `grind-text`, used by the three clients that refuse today.
- [ ] Windows, GTK and the command line ask `picture::mime`; `mime_of`, `image_mime` and `sniff_image_mime` go.
- [ ] A test of `grind text image` with a file that is no picture, and with `--mime`.
- [ ] `grind text image --help`, which says the type is guessed from the extension.
- [ ] `CHANGELOG.md`.

## Caveats

- A command that worked before now fails for a file that is no picture, so the release note goes under
  *Breaking changes* and names `--mime`.
