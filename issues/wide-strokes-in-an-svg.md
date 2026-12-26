<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A wide stroke in an SVG picture can hold a document for minutes

## Problem

A curved line ten million units wide in an embedded SVG takes `usvg` 0.47 about six seconds to parse
in a debug build, and more the wider it is: `usvg::Tree::from_data` measures every stroke by
outlining it, and `tiny-skia-path` 0.12 splits such an outline into more and more pieces.

```xml
<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><path fill="none" stroke="red"
  stroke-width="1e7" d="M7 7C1e7 6 6e6 5e6 9 -1e7C-57 -1e7 -8 1e7 1e7 -49"/></svg>
```

What is drawn too far out is refused before it is rasterised (`out_of_reach`,
`print/src/raster.rs`), but that looks at the tree the parse makes. Metafiles are not affected: the
numbers written into their SVG are bounded (`num`, `print/src/metafile/mod.rs`).

## Proposal

It is upstream's to fix: report it to resvg with the picture above. Reading an SVG's numbers
ourselves before `usvg` does would be a second SVG reader, which a hostile file alone does not
justify.

## To do

- [ ] Report it to resvg (needs the author: it is posted in their name).
- [ ] When a release fixes it and `krilla-svg` has moved to it, add the picture above to
      `print/src/raster.rs`'s test and delete this file.
