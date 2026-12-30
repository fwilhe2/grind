<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Every client suggests a document's title as its file name

## Problem

Saving a document that has no name yet, the browser suggests one from its title, or from its first heading
row or paragraph: `suggested_name`, `sheet_title`, `text_title` and `name_from` in `ui_web/src/save.rs`,
which also leaves out what a file system refuses and cuts at sixty characters. GTK and Windows suggest
*Untitled*. None of the rule needs a browser.

## Proposal

Move it to `grind-open`, beside `save_name`: from an open document to a suggested name.

Decision: **an imported document keeps the name of the file it came from**, as today.

## To do

- [ ] `grind-open`: the function, with the browser's tests moved along.
- [ ] The browser calls it, and its copy goes.
- [ ] GTK's two windows and Windows use it for a new document.
- [ ] The Mac: see what `NSDocument` suggests, and give it this name if it can be given one.
- [ ] The terminal and the command line: decide whether anything there asks for a name.
- [ ] `CHANGELOG.md`, the user guide.
