<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Clean-Room ODF Spreadsheet (ODS) Generation Spec

Reference for an AI agent implementing a clean-room Rust ODS reader *and* writer. No
LibreOffice (LO) source is reproduced here — only grammar facts derived from the OASIS
`OpenDocument-v1.4-schema.rng` (in repo root) and behavioral/architectural facts derived
from *observing and citing* (file + line, never copying) LO's own filter source
(`xmloff/`, `sc/source/filter/xml/`, `package/source/`) and test fixtures.

Goals, in priority order: (1) valid ODF 1.4 on write, (2) round-trips through LibreOffice
with full fidelity (styles/formats/formulas render exactly as intended) in both directions,
(3) reads the wide variety of ODS/FODS files LO itself and third-party tools actually
produce — which are frequently *not* minimal and often contain vendor cruft, unknown
extensions, or minor structural sloppiness — without failing, (4) on write, smallest byte
count that still satisfies (1)+(2). Scope: spreadsheets only. Sections marked **[GENERIC]**
apply verbatim to future odt/odp support; sections marked **[ODS]** are spreadsheet-specific.

Sections 1–7 cover the **write** path (wire format + minimal templates). Sections 8–9 cover
the **read** path: the parsing architecture LO itself uses and why it's structurally
tolerant of messy input, then a concrete playbook of specific tolerance behaviors to
replicate, each cited to the exact LO source mechanism.

---

## 1. Container formats **[GENERIC]**

An ODF document exists in exactly one of two physical forms. Both produce the *same*
logical XML content model (Part 2 schema) — only the packaging differs.

### 1.1 Package form (`.ods`, a ZIP)

Required entries, in this order:

1. `mimetype` — **first entry**, **stored (no compression)**, **zero extra-field length**,
   raw bytes = the ASCII media type string, byte-for-byte, **no trailing newline, no BOM**.
   For spreadsheets: `application/vnd.oasis.opendocument.spreadsheet` (confirmed against
   `package/source/zippackage/ZipPackage.cxx::WriteMimetypeMagicFile`, which writes it with
   `nMethod = STORED` before anything else). Readers (including LO) sniff this at a fixed
   offset to identify the format before parsing any XML — get this exact or the file may be
   misdetected.
2. `META-INF/manifest.xml` — lists every part with its media type (§1.3).
3. `content.xml` — required. Root: `office:document-content`.
4. `styles.xml` — optional but recommended (see §1.4 on when you can skip it).
5. `meta.xml` — optional. Root: `office:document-meta`.
6. `settings.xml` — optional. Root: `office:document-settings`.

All other entries may be `deflate`d normally. All XML parts are UTF-8, declared via
`<?xml version="1.0" encoding="UTF-8"?>`, no BOM.

### 1.2 Flat form (`.fods`, plain XML)

Single XML document, root element `office:document`, which inlines everything the four
package parts would have held, in this fixed order (all but body are optional — see
`office-document` grammar rule):
`office:meta?, office:settings?, office:scripts?, office:font-face-decls?, office:styles?, office:automatic-styles?, office:master-styles?, office:body`.

Root attributes:
```
office:mimetype="application/vnd.oasis.opendocument.spreadsheet"
office:version="1.4"
```
Confirmed ground truth: `sc/qa/unit/data/fods/*.fods` — every LO-authored `.fods` fixture
uses the **plain (non-flat-suffixed)** media type string as `office:mimetype`. The
`-flat-xml` suffixed string (`application/vnd.oasis.opendocument.spreadsheet-flat-xml`,
see `filter/source/config/fragments/types/calc_ODS_FlatXML.xcu`) is only LO's *internal*
UNO type-detection label — it is never written into the file. Do not put `-flat-xml` in
`office:mimetype`; that would make LO fail to detect the file as ODS.
Extension: `.fods` (also detected from plain `.xml` by content sniffing, but prefer `.fods`).

### 1.3 `manifest.xml` (package form only) **[GENERIC]**

Namespace: `urn:oasis:names:tc:opendocument:xmlns:manifest:1.0`, root `manifest:manifest`
with `manifest:version="1.4"`. One `manifest:file-entry` per part, plus one for the package
root itself (`manifest:full-path="/"`) declaring the overall document media type and
version. Minimal ODS manifest:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.4">
 <manifest:file-entry manifest:full-path="/" manifest:version="1.4" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/>
 <manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/>
 <manifest:file-entry manifest:full-path="styles.xml" manifest:media-type="text/xml"/>
</manifest:manifest>
```
Only list parts you actually included (omit the `meta.xml`/`settings.xml` lines if skipped
— but if you include a part in the ZIP, it must be listed here or LO's package layer will
reject/ignore it).

### 1.4 Minimality guidance **[GENERIC]**

- `meta.xml` and `settings.xml` are always safe to omit — LO fills in defaults (generator
  string, view state) silently.
- `styles.xml` may be omitted entirely if you have no named/reusable styles beyond what
  fits in `content.xml`'s own `office:automatic-styles` (automatic-styles is legal in
  *both* `content.xml` and `styles.xml`; content.xml's copy is scoped to that content, and
  omitting `styles.xml` costs you nothing schema-wise). For non-trivial documents keep
  `styles.xml` anyway once you have named (user-facing) cell styles, since
  `office:styles` (named styles) only exists in `styles.xml` / flat root, not in
  `office:document-content`.
- Prefer the flat form for tiny/generated/test documents (fewer moving parts, no zip
  machinery); prefer the package form for anything a human will resave in LO, since that's
  LO's native save format and round-trips more predictably.
- Never declare a namespace prefix you don't use on that part. Each namespace used by that
  document part's XML must be declared on its own root element (parts don't share scope).

---

## 2. Namespaces actually needed for ODS **[ODS]**

Only declare what you use. The core OASIS list (all in the RNG's grammar prologue) plus the
two LO-only extension namespaces:

| Prefix | URI | Needed for |
|---|---|---|
| `office` | `urn:oasis:names:tc:opendocument:xmlns:office:1.0` | always |
| `table` | `urn:oasis:names:tc:opendocument:xmlns:table:1.0` | always (sheet/grid) |
| `style` | `urn:oasis:names:tc:opendocument:xmlns:style:1.0` | any styling |
| `text` | `urn:oasis:names:tc:opendocument:xmlns:text:1.0` | cell text runs (`text:p`) |
| `number` | `urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0` | number/date/currency formats |
| `fo` | `urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0` | fo:* style props (font-size, borders, padding, background-color) |
| `svg` | `urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0` | width/height on some props, e.g. draw objects |
| `of` | `urn:oasis:names:tc:opendocument:xmlns:of:1.2` | whenever a `table:formula` value starts with `of:`. The schema does not check it, but LibreOffice resolves the prefix: measured 2026-11-23 with 26.8.3, `of:=[.A1]+1` is `Err:510` without the declaration and 2 with it, and `=[.A1]+1` is 2 either way |
| `xlink` | `http://www.w3.org/1999/xlink` | hyperlinks in cells, external data links |
| `meta` | `urn:oasis:names:tc:opendocument:xmlns:meta:1.0` | only in `meta.xml` |
| `dc` | `http://purl.org/dc/elements/1.1/` | only in `meta.xml` (dc:title/creator/date) |
| `config` | `urn:oasis:names:tc:opendocument:xmlns:config:1.0` | only in `settings.xml` |
| `loext` | `urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0` | only if using an LO-only extension attribute/element (§6) |
| `calcext` | `urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0` | only for pivot tables / some conditional-format extensions (§6) |

A bare data-only sheet needs only `office` + `table` (see §5.1 template — this is exactly
what LO's own minimal test fixture uses, zero style/number/text namespaces).

---

## 3. Document structure **[ODS]**

### 3.1 `office:document-content` (or the equivalent slice of the flat root)

Fixed child order: `office:scripts?`, `office:font-face-decls?`, `office:automatic-styles?`,
`office:body` (required). `office:body` contains exactly one `office:spreadsheet`.

`office:spreadsheet` content, fixed order:
`table:tracked-changes?`, `text:variable-decls?/text:sequence-decls?/text:user-field-decls?`
(rarely needed), `table:calculation-settings?`, `table:content-validations?`,
`table:label-ranges?`, then `table:table*` (zero or more sheets), then
`table:named-expressions?`.

For a plain grid you only need: `office:body > office:spreadsheet > table:table+`.

### 3.2 `table:table` (one sheet)

```
table:table
  table:table-attlist        (table:name, table:style-name, table:print-ranges, ...)
  table-title? table-desc?
  table-columns-and-groups    -- REQUIRED, at least one table:table-column
  table-rows-and-groups       -- REQUIRED, at least one table:table-row
  table:named-expressions?
```
Both the column block and the row block are **mandatory** (`oneOrMore` in the grammar) —
even an all-empty sheet needs at least one `<table:table-column/>` and one
`<table:table-row>` containing at least one cell. `table:name` should be set (LO uses it as
the visible tab name); avoid `/`, `\`, `[`, `]`, `*`, `?`, `:`, `'` in names for maximum
compatibility with other consumers even though ODF itself doesn't restrict this.

`table:print-ranges` names its own sheet (`Sheet1.A1:Sheet1.B2`, several apart by spaces), and so
does a filter's `table:target-range-address`. `MEASURED` (2026-12-22, LibreOffice 26.8): a print
range naming a sheet the file does not have is ignored, and the whole sheet is printed. A rename
therefore changes both. What a sheet prints is §3.8.

### 3.3 Columns and rows

`table:table-column` is empty (no children), attributes only:
`table:number-columns-repeated`, `table:style-name` (a `table-column`-family style, for
width), `table:default-cell-style-name` (style applied to any cell in this column that
doesn't specify its own `table:style-name` — this is how LO gives a whole unformatted
column a format cheaply), `table:visibility` (`visible|collapse|filter`).

`table:table-row` wraps `oneOrMore` of `table:table-cell | table:covered-table-cell`.
Attributes: `table:number-rows-repeated`, `table:style-name` (a `table-row`-family style,
for height).

**Repeat compression is the main lever for minimal file size.** A sheet used up to row 1000
but only populated through row 20 does *not* need 980 empty `<table:table-row>` elements —
emit one `<table:table-row table:number-rows-repeated="980"><table:table-cell/></table:table-row>`
(or omit the tail rows entirely: ODF/LO treat "not mentioned" the same as "empty default"
up to the sheet's implicit max dimension — but writing a single trailing repeated
empty-row/empty-cell run is the conventional, safest way to bound the sheet size explicitly
without ambiguity). Do the same for repeated empty cells within a row via
`table:number-columns-repeated` on `table:table-cell`.

### 3.4 `table:table-cell`

Attributes (interleaved, all optional except where a value-type forces one):
- `table:number-columns-repeated` — run-length compression, identical cell repeated N times.
- `table:style-name` — a `table-cell`-family style (formatting + number format).
- `table:formula` — string, `of:` grammar, see §4.
- `table:content-validation-name` — links to a `table:content-validations` entry.
- one of the **value-type groups** (`common-value-and-type-attlist`, mutually exclusive):

| `office:value-type` | required companion attribute | notes |
|---|---|---|
| `float` | `office:value` (xsd:double) | plain number |
| `percentage` | `office:value` (xsd:double, e.g. `0.5` for 50%) | pair with a `number:percentage-style` |
| `currency` | `office:value` + optional `office:currency` (ISO 4217 code, e.g. `EUR`) | pair with a `number:currency-style` |
| `date` | `office:date-value` (ISO 8601 date or dateTime) | actual calendar date, no epoch ambiguity |
| `time` | `office:time-value` (ISO 8601 duration, e.g. `PT13H30M00S`) | |
| `boolean` | `office:boolean-value` (`true`/`false`) | |
| `string` | optional `office:string-value` | if omitted, the display text (`text:p` children) *is* the value |
| `error` | optional `office:string-value` | formula error cells |

**`office:value` is xsd:double, but LibreOffice writes it at 15 significant digits.** A
double needs up to 17 to round-trip, so a value LO has saved is not necessarily the value
that was in memory: `1/3` comes back as `0.333333333333333`. This is not a Calc decision but
a platform-wide one — every ODF double goes through `sax::Converter::convertDouble`
(`sax/source/tools/converter.cxx:779`), which asks `rtl::math::doubleToUStringBuffer` for
`rtl_math_StringFormat_Automatic`. LO's own reader carries a special case for the fallout:
`sal/rtl/math.cxx:364-366` recognises `1.79769313486232e+308` as the `DBL_MAX` it
"wrote everywhere", because at 15 digits the largest double no longer parses back.

Consequences for a writer, both worth having:
- Emitting full precision ourselves is correct and safe — LO reads all 17 digits fine; it
  simply will not write them back.
- Any round-trip check through LO must compare doubles at 15 significant digits. Insisting
  on exact equality is not a stricter test, it is a test of LibreOffice's serialiser.

- span/merge attributes (`table-table-cell-attlist-extra`): `table:number-columns-spanned`,
  `table:number-rows-spanned` (merged cell — only on the top-left cell; the covered cells
  underneath must each be written as `<table:covered-table-cell/>`, not omitted and not
  `table:table-cell`), and `table:number-matrix-columns-spanned` /
  `table:number-matrix-rows-spanned` for legacy array-formula ranges (modern dynamic-array
  spill uses `loext:spill`, §6, instead — the matrix-spanned attributes are the old
  ODF 1.2-style array formula, still valid and simpler if you don't need LO's
  spill-recalculation behavior).

  **What LibreOffice does with them — measured** (2026-10-04, LibreOffice 26.8, through loop C's
  `merged` case and `samples/Quarterly Sales Report.fods`):
  - it writes both span attributes on the top-left cell, `table:number-rows-spanned="1"`
    included, and a run of covered cells as one `table:covered-table-cell` with
    `table:number-columns-repeated`;
  - a covered cell carries a `table:style-name` of its own when it has one — that is where the
    border on a merge's right or bottom edge lives;
  - a **value in a covered cell survives** its round trip: written into one by us, read back
    from LibreOffice's conversion unchanged. LibreOffice keeps it out of sight rather than
    dropping it, so this model reads and writes a covered cell's content like any other cell's
    and only a shell's drawing hides it;
  - only the spans we wrote come back: a merge one row tall stays one row tall, and a block two
    rows deep stays anchored where it was.

Cell content: zero or more `text:p` (display paragraphs). **A bare `<table:table-cell/>`
with no attributes at all is a valid, correctly-typed empty cell** — this is the single most
common minimal-size element in a sheet.

An empty cell that only carries a style (formatted but no value) is
`<table:table-cell table:style-name="..."/>` — no value-type needed.

---

### 3.5 A checkbox in a cell — `MEASURED` (2026-10-04, LibreOffice 26.8)

Measured by converting an Excel workbook with 44 form-control checkboxes
(`soffice --convert-to fods`; the workbook's shape is rebuilt in `xlsx/tests/checklist.rs`) and
reading the output, then by loop C's `checkboxes` case:

- The control is **two elements**. `office:forms` is the first child of `table:table`
  (rng:15958, before `table:shapes` and the columns) and holds one `form:form`, which holds one
  `form:checkbox` per control. Each carries `xml:id` and `form:id` (the same value),
  `form:name`, and `form:linked-cell="Checkliste.E5"`, a cell address with its sheet. It also
  carries a `form:properties` block of LibreOffice's own properties (`ControlTypeinMSO`,
  `ObjIDinMSO`, …) that says nothing a reader needs.
- The **shape** is a `draw:control` *inside the cell it sits in* (`table:table-cell`'s content
  admits shapes), naming the checkbox with `draw:control="control1"` (an IDREF to that
  `xml:id`), with `svg:x="0cm" svg:y="0cm"` relative to the cell, a size, and
  `table:end-cell-address` equal to the same cell for a control that fits in it.
- **The state is the linked cell's value.** TRUE in the cell is ticked, FALSE is not, and
  ticking writes the boolean back. LibreOffice *mirrors* that into `form:current-state` on save:
  `checked` beside a linked cell holding TRUE, and nothing beside one holding FALSE. The reader
  ignores `form:current-state` on a linked checkbox for that reason, since it says nothing the
  cell does not. A checkbox with no linked cell keeps its own `form:current-state`
  (`checked`/`unchecked`, rng:9736), and that one round-trips.
- **A control with no `form:name` comes back named** `unnamed0`, `unnamed1`, … in document
  order. That's the oracle filling in a default, so loop C compares a name only where the
  document gave one.
- **What this writer spells** — `office:forms` with one `form:form`, each `form:checkbox` with
  `xml:id` = `form:id`, and a `draw:control` of 0.5 cm square at `svg:x="0cm" svg:y="0cm"` in
  its cell with no `table:end-cell-address` — comes back from LibreOffice in the same cell with
  the same link, in both forms (loop C's `checkboxes` case, which includes a link to another
  sheet).
- **A checkbox in a cell a merge covers stays there** (2026-12-22, LibreOffice 26.8): its
  `draw:control` is a child of the `table:covered-table-cell`, and LibreOffice reads and saves it
  so.

The model reads exactly that and nothing else of `office:forms`: a checkbox, the cell it sits
in, the cell it is linked to, its name and label, and its own state when unlinked. Any other
form control is not modelled. A save that changes a sheet's checkboxes refuses rather than drop
one (R6's guard).

### 3.6 A conditional-format rule — `MEASURED` (2026-10-05, LibreOffice 26.8)

Measured by converting `checkliste-finanziell-gut-aufgestellt.xlsx` (one `<cfRule type="expression">`
over ten ranges, `$E5=TRUE`, with a `dxf` that sets only a fill) to `.fods`, then again with every
`calcext:conditional-formats` block deleted and converted back to `.xlsx`. These answer
`doc/conditional-format.md` §3 Q1–Q3.

- **LibreOffice writes the standard spelling as well as its own.** Each rule's `dxf` becomes a
  cell style named `ConditionalStyle_5f_N` (`style:display-name="ConditionalStyle_N"`,
  `style:parent-style-name="Default"`) holding *only* the properties the `dxf` set —
  `<style:table-cell-properties fo:background-color="#97e8ca"/>`. Every cell style of a cell
  inside the rule's range then carries
  `<style:map style:condition="is-true-formula([.$E5]=1)" style:apply-style-name="ConditionalStyle_5f_1" style:base-cell-address="Checkliste.B5"/>`
  (`style:map` is the **last** child of the `style:style`). The condition is OpenFormula in
  ODF syntax, wrapped in `is-true-formula(…)`; `$E5=TRUE` came back as `[.$E5]=1`.
- **`style:base-cell-address` is the range's top-left cell**, the same on every cell's style
  however far from it, and is what makes `$E5` relative: B5 and C7 both name `Checkliste.B5`.
  The sheet name is prefixed and dotted (`Checkliste.B5`).
- **LibreOffice's own spelling is a second copy of the same rule**, in the sheet after the last
  row: `<calcext:conditional-formats><calcext:conditional-format calcext:target-range-address="Checkliste.B5:Checkliste.C7 …">`
  holding `<calcext:condition calcext:apply-style-name="ConditionalStyle_1" calcext:value="formula-is([.$E5]=1)" calcext:base-cell-address="Checkliste.B5"/>`.
  The target range is a space-separated list of sheet-qualified ranges, one rule over several
  ranges. Different rules with the same condition and style but different base cells stay
  separate (`B54:C55` and `D54:D55` above are two, because Excel's file had two).
- **Reading needs only the standard one.** With every `calcext:conditional-formats` block
  deleted, LibreOffice still opened the file and wrote back 20 `<conditionalFormatting>` ranges
  with `type="expression"` rules — so `style:map` + `is-true-formula` + `style:base-cell-address`
  is enough for the oracle, and R2 (schema-valid output) costs nothing.
- **Q3 (N base styles → N maps)**: the same rule appears as a `style:map` in every distinct
  cell style the range's cells use (`ce4` and `ce6` above, different backgrounds, same map).
  **On read it merges them again**: a hand-written file whose `B2:C3` cells use two cell
  styles (bold and italic), each carrying the same `style:map` with the same
  `style:base-cell-address`, came back with **one**
  `calcext:conditional-format calcext:target-range-address="Sheet1.B2:Sheet1.C3"`. So a rule is
  identified by (condition, applied style, base cell), and the cells carrying it are its range.
- **Q4 (priority): the first true `style:map` wins.** A cell whose style carries
  `is-true-formula([.A1]>0)` → `Red` and then `is-true-formula([.A1]>1)` → `Green`, with
  `A1 = 5`, renders red (PNG through `--convert-to png`), and the calcext copy keeps the two
  conditions in that order. Row 3 of the same file (`$A3 = 0`) was drawn uncoloured, so
  `[.$A2]` is shifted per row from the base cell, as the plan assumed.
- **The first true rule is drawn whole**: with the first rule setting only a red text colour
  and the second only a green fill, both true, the cell was drawn with red text and **no**
  fill — LibreOffice does not merge the properties of every true rule, as Excel does
  (`doc/xlsx-format.md` §4.12).
- **An applied style must be a common style.** The same file with `Red` and `Green` moved into
  `office:automatic-styles` kept its maps but drew nothing at all. A writer declares a rule's
  style in `office:styles`.
- **LibreOffice's `calcext:value`** spells the three standard kinds `formula-is(…)`,
  `between(a,b)`/`not-between(a,b)` and a bare comparison (`>3`, `!="x"`); the kinds with no
  standard spelling (`contains-text(…)`, `top-elements(n)`, …) appear only there.
- **Blank cells carry a rule like any other** (`MEASURED` 2026-12-22, five rules over blanks,
  `sheet/tests/data/samples/rules-past-the-data.fods`). LibreOffice writes rows down to the end of
  the rule and no further, blank ones as one repeated row, over an empty sheet as well. It names
  the ruled style as the column's `table:default-cell-style-name` where that is the column's
  commonest style, and then writes `table:style-name="Default"` on the cells beside the rule:
  **a cell with no style of its own under such a column has the rule**. One blank element may
  stand for cells under several columns, each with its own column's default
  (`<table:table-cell table:number-columns-repeated="3"/>` over `Default`, `ce3`, `ce3`).
- **Not carried by a rule**: a colour scale (`<cfRule type="colorScale">`, `H5` in the sample)
  comes out as a `calcext:color-scale` and no `style:map` at all.

**LibreOffice's block beside the maps** — `MEASURED` (2026-12-29, LibreOffice 26.8.4, hand-written
files converted to `.fods` and drawn as PDF; `sheet/tests/data/samples/rules-beside-bars.fods`):

- **One `calcext:conditional-formats` on any sheet hides every `style:map` of the document.** The
  same map draws in a file without one, and draws nothing and is not written back where another
  sheet has a block, whether it holds a data bar, plain rules or nothing at all.
- **A cell's maps say only the first of its formats.** Two `calcext:conditional-format`s over the
  same cells are both kept in the block, but the cells' style gets the conditions of the
  first one alone. So rules are read from both, and the block settles what both say.
- **Of formats that share cells, the one that stands first wins**, whole, as with maps. One rule
  per format, in the rules' order, says the same as one format with several conditions.
- **One rule may come back as two formats**: a map list per distinct cell style becomes a format
  each, so a rule that shares only some of its cells with another is in both.
- **A rule and a data bar on one cell are both drawn**, from one format or from two: the bar over the
  rule's background.
- `calcext:apply-style-name` is the style's **display name**: `My_Red` finds
  `style:name="My_5f_Red" style:display-name="My_Red"`, and `My_5f_Red` finds nothing.
- `calcext:base-cell-address` need not be in the range. A `calcext:target-range-address` that names a
  sheet the document does not have loses the format, so a renamed sheet's block is respelled.
- The block is the last child of its table, after `table:named-expressions`.

**A data bar** (`calcext:data-bar`, no ODF spelling) — `MEASURED` (the same day; lengths in
percent of the cell, read off the drawn page):

- **The ends** are its two `calcext:formatting-entry`, shortest first. `minimum`/`maximum` are the
  range's smallest and largest number; `auto-minimum` is the smaller of that and 0, `auto-maximum`
  the larger; `number` is itself; `percent` *p* is *p* % of the way from the smallest to the largest, and
  `percentile` *p* is `PERCENTILE` of the range (0, 1, 2, 3, 100 at 10 and 75: 0.4 and 3).
  `formula` is read with or without a leading `=` and written with one.
- **`calcext:axis-position`** absent: bars start at zero, which lies where it falls between the ends.
  −1…4 puts the axis at 20 %; all negative puts it at the right edge. `middle`: at 50 %, for numbers
  all on one side as well, and each side is as long as the larger of the two ends (−1 of 4 is 13 %). `none`: no axis, every bar
  from the left edge, a negative number's in the negative colour.
- **`calcext:min-length` and `max-length`** (0 and 100 when absent) work **only with
  `axis-position="none"`**: the shortest end is drawn at one and the longest at the other, linearly (1…5 at
  10 and 90: 10, 30, 50, 70, 90). A number past an end is drawn as that end. With an axis they are
  kept and ignored.
- **A number at the shortest end has no bar** unless `min-length` gives it one, so a range of equal
  numbers between `minimum` and `maximum` has none, and between the automatic ends a full one.
- **Ends the wrong way round** (4 and 2): a number above the longest end has a full bar, any other none.
- **Defaults**: `positive-color` and `axis-color` black, `negative-color` the positive one,
  `gradient` true, `show-value` true. LibreOffice writes `gradient` and `show-value` only when they are
  `false`, `min-length` only when it is not 0, and `max-length`, `positive-color` and `axis-color` always.
- **A gradient** runs from the colour at the axis to white at the bar's end; `gradient="false"` is
  the one colour. `show-value="false"` leaves the number out.
- **What has a bar**: numbers, and `TRUE` as 1. Text, a formula's text, a blank and an error have none and do
  not count towards the ends.
- **Two bars on one cell**: the first is drawn.
- **Several ranges** are one set of numbers for the ends.

### 3.7 Frozen rows and columns — `MEASURED` (2026-12-01, LibreOffice 26.8.3)

ODF has no element for them: they are LibreOffice's **view settings**, `config:` items in
`settings.xml` (the flat form's `office:settings`), never in `content.xml`. Read from
`sc/qa/unit/data/ods/tdf138507.ods` in a LibreOffice checkout (a sheet frozen at `B2`), then
narrowed by converting hand-written flat documents to `.xlsx` with `soffice --convert-to` and
reading the `<pane>` it wrote:

- The path is `config:config-item-set config:name="ooo:view-settings"` →
  `config:config-item-map-indexed config:name="Views"` → one `config:config-item-map-entry` →
  `config:config-item-map-named config:name="Tables"` → one `config:config-item-map-entry`
  whose `config:name` is the sheet's name.
- In that entry, `HorizontalSplitMode` (`short`) `2` with `HorizontalSplitPosition` (`int`) *n*
  freezes the first *n* **columns** (Excel's `xSplit`); `VerticalSplitMode` `2` with
  `VerticalSplitPosition` *n* the first *n* **rows** (`ySplit`). Either pair alone freezes one
  axis. Mode `0` is no split; `1` is a movable split, whose position is in pixels rather than
  tracks, and is not a freeze.
- Those four items are all it needs: `ViewId`, `ActiveTable`, `PositionRight`/`PositionBottom`
  (which column and row the scrolled panes start at) and every other item may be left out.
- **`config:name="ooo:view-settings"` is read as a qualified name**: in a flat document that
  does not declare `xmlns:ooo="http://openoffice.org/2004/office"`, the whole set is ignored,
  freeze and all.
- `soffice --convert-to fods` (or `ods`) of a document with frozen panes writes **no** view
  settings — a headless conversion has no view to save — so loop C cannot see a freeze through
  ODF. Through `--convert-to xlsx` it can: the freeze comes out as
  `<pane xSplit= ySplit= state="frozen">`.

What this writer spells for a frozen sheet is exactly those four items (two for one axis) in
that path, with `ooo` declared; a sheet with no freeze gets no entry. A document read from a
file keeps the file's own `settings.xml` unless a freeze changed, and then only the entries of
the sheets whose freeze differs from what the file says are touched: their four items and
`PositionRight`/`PositionBottom` (where the scrolled panes start, stale once the split moves)
replaced, every other item theirs. A file with no view settings gets the whole set; one whose
settings are not spelled with LibreOffice's `config:` prefix refuses the save rather than drop
the freeze (`sheet/src/odf/settings.rs`).

### 3.8 What a sheet prints — `MEASURED` (2026-12-24, LibreOffice 26.2.5.2)

Small hand-written flat documents, one attribute apart, converted with `soffice --convert-to pdf`,
and the text, fills and strokes read back out of each page's content stream; the inserts and
deletes through the UNO API. Two notes on what was *not* read: nothing below comes from
LibreOffice's source, and what was not measured is listed at the end as `UNVERIFIED`. The documents of
`print/tests/sheet.rs` come out on the same pages, every cell in the same place, in 26.8.3.1.

**Which sheets, and which cells.**

- `table:print-ranges` (rng:16038) prints those rectangles and nothing else, each starting a page
  of its own, in the order written. An empty value is no range.
- With no range, `table:print="false"` (rng:16033) prints nothing of the sheet; beside a range it
  says nothing. One sheet's ranges do not stop another without any from printing whole.
- A hidden sheet (`table:display="false"`) does not print. Hidden and filtered rows and columns
  take no room.
- With no range, what prints runs from A1 to the last row and column holding anything drawn: a
  value, a fill, a border, a merge, a chart. Text running on over empty cells past the last column
  counts as far as it reaches, for the scale as well. A stated range is taken as it is: neither
  cut to what it holds nor widened by text running out of it.
- **A page with nothing on it but fills is not printed**, gridlines or not, and takes no number.
  A page with only a border on it is. A document with nothing at all prints one empty page.

**The page.** The table's style names it with `style:master-page-name` (rng:12803). A table whose
style names none, or one the file does not have, prints on the master page called `Default`, not on
the first and not on `Standard`. With no `Default` either, LibreOffice's own: A4 here, 2 cm margins,
the sheet's name centred above and `Page N` centred below, 0.75 cm of header and of footer of which
0.25 cm is the space to the cells.

- A page layout that states no margins has 2 cm ones, and one that states no size is A4.
- `style:print-orientation` changes nothing when the size is stated.

**Lengths.** A length is rounded to 1/100 mm and that to a twip (1/1440 in); the sums are of those.
So eight columns of 2.125 cm (1205 twips) do not fit 17 cm (9638), and eleven of 1.5455 cm do. A
column with no width is 1280 twips, a row with no height 256. A row with no height, or one that says
`style:use-optimal-row-height="true"`, is measured again and is as tall as its tallest cell needs:
a line of 20 pt text 24.3 pt, whatever height is stated.

**Where a page ends.** Before the first row, or column, that does not fit whole; one bigger than the
page has a page of its own and is cut at its edge. `fo:break-before="page"` (rng:1297) on a row's or
column's style starts a page there; on a hidden row, at the next one shown.
`fo:break-after="page"` and `text:soft-page-break` do nothing. A merged cell that a page break goes
through is drawn on both pages, each showing its own part. Pages run down and then across, and with
`style:print-page-order="ltr"` (rng:12322) across and then down.

**Repeated rows and columns** — `table:table-header-rows` (rng:16214) and
`table:table-header-columns` (rng:16207) — print again at the top or left of every page that starts
after them, and take their room there. The page that has them in their own place does not repeat
them. A print range that starts below them has them on its first page too; one that ends above them
never has. Several groups in one sheet are one, from the first's first row to the last's last,
whatever is between them. A page break inside them does nothing.

**The scale** (rng:12340-12356) is a whole percentage of everything, header and footer included:

| Attribute | Meaning |
|---|---|
| `style:scale-to="50%"` | that scale, at least 10 % |
| `style:scale-to-pages="N"` | the largest scale up to 100 % at which a print range takes at most N pages; `0` is none |
| `style:scale-to-X`, `style:scale-to-Y` | the same, at most so many across and so many down; `0` or missing is any number. The `loext:` spelling is read too |

`scale-to-pages` outranks `scale-to`. Each print range of a sheet is scaled for itself. A range
fits when the sum of its unscaled lengths, times the scale, is no more than the page has; rows of
a stated range below the last with anything in it are left out of that sum, columns are not. Page
breaks in the styles hold under `scale-to`, not under `scale-to-pages`, and with `X` and `Y` only
in the direction left free.

**What is drawn.** `style:print` (rng:12304) lists it. With no attribute: cells, zeros, charts; no
gridlines, no headings. With one, only what it lists beside the cells: without `zero-values` a cell
holding 0 is blank, without `charts` a chart is. `grid` rules a black hairline (0.1 pt) round every
cell of what prints, over fills and text; `headers` adds the column letters above, 256 twips high,
and the row numbers to the left, 567 wide (1 cm) however long the numbers, centred, scaled with the
rest. `style:table-centering` (rng:12364) `horizontal`, `vertical` or `both` centres what is on the
page between the margins, headings included.

- Text sits 0.35 mm in from a cell's edges, and at the foot of the cell unless the style says
  otherwise (§5.1). Text too long for its cell runs on over empty neighbours, cut where one holds
  something: right of a left-aligned one, left of a right-aligned one, both ways from a centred
  one. Its tail is not drawn on the next page.
- Lines too many for the row are cut at the cell's edge, the ones left out being the first for text at
  the foot, the last for text at the top and both for text in the middle.

**Header and footer** — `style:header`, `style:footer` of the master page:

- There is one only where the page layout's `style:header-style` holds a
  `style:header-footer-properties` (rng:11975) with an `fo:min-height` or `svg:height`, and the
  master's element does not say `style:display="false"`.
- Its height comes off the page inside the margin and **includes** the space to the cells
  (`fo:margin-bottom` of a header, `fo:margin-top` of a footer): `fo:min-height` is the least it
  takes, more when its text and that space need more; `svg:height` is what it takes.
- `fo:margin-left` and `-right` narrow it. Missing, LibreOffice takes 2 cm for each, which moves
  only a left or right region; LibreOffice itself always writes them.
- `style:region-left`, `-center`, `-right` (rng:12675) are set left, centred and right, each in
  the middle of the height there is; paragraphs outside a region are the centre one.
- `text:sheet-name`, `text:page-number`, `text:page-count` and `text:title` are filled per page,
  numbers in the page layout's `style:num-format`. The count is of the whole document. A document
  with no title gives its file's name without the ending.
- Pages count on from sheet to sheet while the master page stays the same. A sheet on another
  starts at that layout's `style:first-page-number` (rng:12330), 1 when it states none, and
  `continue` counts on.
- `style:header-first` is the header of the first page of such a run, `style:header-left` of a
  page with an even number, unless it says `style:display="false"`.

**Rows and columns put in or taken out.** Print ranges and repeated rows and columns follow the
reference rule (`doc/insert-rows.md` §1), so rows put in before the first repeated one are not
repeated. A page break goes with its row, and with it when it is deleted. LibreOffice keeps one row
of a range whose rows are all deleted; here the range goes.

`UNVERIFIED`, and so not built: `style:print`'s `annotations`, `formulas`, `objects` and `drawings`;
`fo:border`, `fo:padding` and `fo:background-color` of the page and of a header (seen to be drawn,
their exact boxes not worked out); a scale below 10 %, where LibreOffice's result is not a pattern;
`text:date`, `text:time`, `text:file-name` and `text:author-name` in a header, which LibreOffice
fills from the moment, the machine and the person printing.

### 3.9 A comment on a cell — `MEASURED` (2026-12-25, LibreOffice 26.8.3.1)

Measured by writing a flat document with one case per cell, converting it with
`soffice --convert-to fods` in the pinned image and reading the output; validity with `jing -i`.

**The element.** `office:annotation` (rng:7619) is a child of the cell, at most one, and the schema
puts it before the cell's `text:p` (rng:16131). In it, in this order and all optional:
`dc:creator`, `dc:date` (an `xsd:dateTime`: a date alone is invalid), `meta:date-string`,
`meta:creator-initials`, then any number of `text:p` and `text:list`. The smallest valid one is
`<office:annotation><text:p>…</text:p></office:annotation>`. An empty cell can have one, and so can
a formula cell and a `table:covered-table-cell`.

**What LibreOffice reads, and writes back:**

| In the file | Comes back as |
|---|---|
| `dc:creator` | the same; an empty one is left out. `dc:creator` after the text is read too |
| `dc:date` `2026-03-04T05:06:07` | the same |
| `dc:date` with a fraction | the fraction dropped |
| `dc:date` `2026-03-04` | `2026-03-04T00:00:00` |
| `dc:date` with `Z` or an offset | converted, the zone dropped: `05:06:07+02:00` is `03:06:07` (the container's clock is UTC) |
| **no `dc:date`**, an empty one or one that is no date | **the moment the file was opened** |
| `meta:date-string` | never kept, and does not stop the date above from being made up |
| `meta:creator-initials`, `office:name` | dropped |
| several `text:p`, an empty one among them | the same paragraphs |
| `text:span`, `text:a`, `text:s`, `text:tab`, `text:line-break` | the same |
| `text:list` | one plain `text:p` per item |
| no paragraph, or one empty `text:p` | **no comment at all**, its author gone too; one of spaces only is kept |
| two annotations in one cell | the second |
| an annotation after the cell's `text:p` | read, and written before it |
| a cell with `table:number-columns-repeated`, or a repeated row | one comment on every cell of the run |

**Whether it is shown.** `office:display="true"` (rng:7652) keeps the box open on the sheet. Missing
and `false` are the same, a comment shown only on hover, and LibreOffice then writes no attribute. In
a hidden row a shown comment stays `office:display="true"`, with a `drawooo:display="printer"`
beside it.

**The box** is a shape's attributes: `svg:x`, `svg:y`, `svg:width`, `svg:height`,
`draw:caption-point-x` and `-y`, `draw:style-name`. None is needed: LibreOffice places a box without
them right of its cell, 1.14 in wide and as high as its text. With all four `svg:` ones a shown box
stays where it was put.

**What follows for a writer.** A comment is written with its `dc:date` whenever it has one. One that
has none is written without, and LibreOffice will date it the next time it opens and saves the file,
so loop C compares a date only where the document gave one. An empty comment is not written.

A thread of replies from Excel is a `loext:threaded-comment` in the annotation, before its `text:p`,
and a `loext:persons` in `office:spreadsheet`. Neither is in the schema, so R2 keeps this writer from
making them.

`UNVERIFIED`, and so not built: how a comment prints (`style:print`'s `annotations`, §3.8).

### 3.10 A link in a cell — `MEASURED` (2026-12-25, LibreOffice 26.8.3.1)

Measured as §3.9 was, one case per cell, validity with `jing -i`.

**The element.** `text:a` (rng:16452) stands in the cell's `text:p` round the text that is the link,
so a cell can have several and text beside them. `xlink:type="simple"` and `xlink:href` are both
required. A cell has no link of its own: `xlink:href` on `table:table-cell` is invalid, and
LibreOffice ignores it.

**What LibreOffice reads, and writes back:**

| In the file | Comes back as |
|---|---|
| a link, several in a paragraph, one in each of several, text before and after | the same |
| no `xlink:type` | read, and written with it |
| `xlink:href=""`, or none | a link with an empty address |
| a link with no text | a link round one space |
| a link in a `text:span` | the same |
| **a `text:span` in a link** | **the span and its text lost**, what follows it in the link kept |
| **a `text:s`, `text:tab` or `text:line-break` in a link** | **the element lost**, the text on both sides joined; next to the link it is kept, and so is a single space in it, first or last too |
| **a link in a number's or a formula's cell** | **no link**: the value and its text stay |
| `office:target-frame-name` | the same |
| `office:title`, `office:name`, `xlink:show`, both style names | dropped |
| a space in the address | `%20`; a letter outside ASCII stays as it is |
| `file:///…`, `other.ods` | relative to where the file is written, one `../` more than the folder needs: a package's own top counts as a folder, in the flat form too |

**A place in the document** is an address that starts with `#`: `#Data.B2`, `#$Data.$B$2`,
`#'My Data'.A1`, `#A1`, `#Data` for a sheet, `#total` for a name. Each comes back as it was written,
Excel's own `#Data!B2` included, and in the export to Excel all of them are places.

**What follows for a writer.** A link goes on a text cell only, never round a span or an element
that stands for white space, and its text is never empty: a link over two spaces is two links.
`javascript:` and every other scheme come back unread, so what may be opened is the reader's
decision, not the file's.

`UNVERIFIED`, and so not built: where LibreOffice goes for a `#word` that is a sheet's name and a
defined name both.

### 3.11 What a cell accepts — `MEASURED` (2026-12-25, LibreOffice 26.8.3.1)

Measured as §3.9 was, and from workbooks (`doc/xlsx-format.md` §4.19).

**The elements.** `table:content-validations` (rng:14292) comes before the first `table:table`, with
a `table:content-validation` for each rule; a cell names its rule in `table:content-validation-name`
(rng:16072), an empty cell and a run of repeated ones too. A name no rule has is ignored. A rule has
`table:name`, `table:condition`, `table:allow-empty-cell` (`true` when missing),
`table:display-list` (`unsorted` when missing, `sort-ascending`, or `none`, below), and
`table:base-cell-address`, the cell its relative references are written for; without one it was read
all the same. In it, both optional: `table:help-message` and `table:error-message`, each with
`table:title`, `table:display` (**`false` when missing**) and a `text:p` per line, and the second
with `table:message-type` (`stop` when missing, `warning`, `information`).

The schema takes any string as the condition. **These are the ones LibreOffice reads**, `of:` before
each; without a prefix, and with `oooc:`, they read the same:

| Condition | A cell may hold |
|---|---|
| `cell-content-is-whole-number() and C` | a whole number for which C is true |
| `cell-content-is-decimal-number() and C` | any number for which it is |
| `cell-content-is-date() and C`, `cell-content-is-time() and C` | a date, a time |
| `cell-content-text-length()>3`, `cell-content-text-length-is-between(2,5)`, `…-is-not-between(2,5)` | text of that length |
| `cell-content-is-in-list("red";"2.5")` | one of these, a number in quotes too (below); a `;` in quotes is text |
| `cell-content-is-in-list([$Data.$A$1:.$A$3])`, `…(choices)` | what these cells, or a named range's, hold |
| `is-true-formula([.B1]>[.C1])` | anything while the formula is true |

C is `cell-content()` with `=`, `!=`, `<`, `<=`, `>` or `>=` and an expression, or
`cell-content-is-between(a,b)`, or `cell-content-is-not-between(a,b)`. The two bounds are any
expressions with a **comma** between them, where a function's own arguments have semicolons:
`cell-content-is-between(MAX(1;2),10)`.

**What it does not read**, leaving a rule with no condition, which accepts everything: a comparison
with no type before it (`cell-content()>5`), a type with none after it (`cell-content-is-date()`),
`cell-content-is-text()`, capitals, and a `;` between the bounds. `<>` is not "not equal": it comes
back as `<>3` and not as `!=3`, so it is read as something else, and a writer writes `!=`. A rule
that reads as none keeps its messages, and loses its `table:allow-empty-cell`.

**A list without its button** cannot be written so that both sides agree. The schema's word is `none`
(rng:16414), which LibreOffice reads as `unsorted` and shows the button; its own word is `no`, the
only one it hides the button for, and that is invalid. R2 outranks it: a writer writes `none`, and
a reader takes both.

**What a rule accepts** (measured 2026-12-26: a macro ran *Mark Invalid Data*, `showInvalid`, over
a rule and a value per cell).

- **An empty cell** is accepted when `table:allow-empty-cell` is `true` and refused when it is
  `false`, whatever the condition. A cell holding an empty *text* is judged by the condition.
- **A list of literals** holds what somebody would type. An entry that reads as a number, a date,
  a percentage or a logical (`"2"`, `"2026-01-01"`, `"5%"`, `"TRUE"`) accepts that value and not
  the same characters as text; in en-US `"1,5"` is text. Text is compared without regard to case,
  and spaces count: `" a "` is not `a`. An entry `""` accepts nothing.
- **Numbers without quotes** (`(1;2.5;3)`) accept nothing at all, and nor does a list with one of
  them in it (`("red";1)`). LibreOffice writes `"1";"2.5";"3"`, and so does a writer here; a reader
  keeps a rule with the other and refuses nothing by it.
- **A list from cells, a name or a formula** (`IF([.$B$1]=1;[.$F$1:.$F$3];[.$G$1:.$G$3])`,
  `{"p";"q"}`) compares text without case and keeps a number and a text apart, TRUE matches a
  logical TRUE, a rectangle offers all its cells, and a blank cell among them accepts an empty text.
  A name nothing defines accepts nothing.
- **A whole number** is any value without a fraction, a date among them. **A decimal, a date and a
  time** are any number: 46023 passes a date's rule and 1.5 a time's, and TRUE is 1. Text never
  passes any of the four, `3` typed as text neither. Numbers that differ in their last bits are
  equal (`3.0000000000000004` is 3).
- **Two bounds** are both included, and the smaller is the lower one whichever comes first.
- **A bound that is text**, a cell's or a literal, accepts nothing. An empty cell, an error and a
  range of several cells count as 0.
- **A length** counts UTF-16 units: an emoji is 2. A number's is that of its text in the input
  line, `12345` being 5, TRUE 4 and `DATE(2026;1;1)` 10.
- **`is-true-formula`** accepts on TRUE and any number but 0; a text (`"TRUE"`), an empty cell and an
  error refuse. The formula reads the cell as it would be, and `cell-content()` in it is an error.
- A `<>` refused 2, 3 and 4 alike after `<>3`: a reader keeps such a rule and refuses nothing by it.

`UNVERIFIED`, and so not built: `table:error-macro` and `office:event-listeners`.

## 4. Formulas **[ODS]**

`table:formula` is a plain string attribute (schema type: unrestricted `string` — the `of:`
prefix is a convention, not a namespace-resolved requirement, but write it anyway since
every real consumer expects OpenFormula syntax when they see it):

```
table:formula="of:=SUM([.A1:.A10])"
```

Reference syntax (OpenFormula, ODF Part 4):
- `[.A1]` — relative reference on the current sheet.
- `[.$A$1]` — absolute column/row (Excel's `$A$1` equivalent).
- `[Sheet1.A1]` / `[Sheet1.A1:Sheet1.B2]` — cross-sheet reference/range.
- `[.A1:.A10]` — range on current sheet.
Function names are the OpenFormula canonical names (mostly identical to Excel's, e.g.
`SUM`, `IF`, `VLOOKUP`); vendor-specific functions LO recognizes but ODF doesn't standardize
are namespaced, e.g. `COM.MICROSOFT.UNIQUE(...)` (observed in
`sc/qa/unit/data/fods/DynamicArraySpill.fods`).

**Always write a cached result alongside the formula** (`office:value-type` +
`office:value`/`office:string-value`/etc., exactly as if it were a plain value cell, plus
`table:formula`). LO displays the cached value immediately and only recalculates lazily
(on edit, or if the document's calc settings force recalc-on-load); an omitted cached value
is schema-legal but shows blank/0 until the next recalculation.

Named ranges: `table:named-expressions` (document- or sheet-scoped) contains
`table:named-range table:name="Foo" table:cell-range-address="Sheet1.$A$1:.$A$10" table:base-cell-address="Sheet1.$A$1"`. Formulas reference it by bare name: `of:=SUM(Foo)`.

### 4.1 What functions do where Part 4 is silent — `MEASURED` (2026-10-12, 2026-10-18 and 2026-11-09, LibreOffice 26.8)

The functions `doc/small-group.md`'s second half admits are implemented from Part 4; this is
the list of what the spec leaves open and the oracle answered, so the code can cite a
measurement rather than a guess. Method: a flat document holding the fixture of
`sheet/src/formula/funcs/beyond.rs` and one formula per row with **no cached value**,
converted with `soffice --headless --convert-to fods` under a private profile, and the cached
values read back.

**Host settings first.** A document with no `table:calculation-settings` is read by
LibreOffice with **regular expressions on**: `SEARCH("p*e";"apple")` is 5, because `p*e` is
"zero or more `p`, then `e`". ODF's own default for `table:use-regular-expressions` is
`true`. This build settled on wildcards instead (`sheet/src/formula/wildcard.rs`), so every
measurement below was taken with `<table:calculation-settings table:use-wildcards="true"
table:use-regular-expressions="false"/>` — the reading this build gives every document.

| Call | LibreOffice | Spec | Decision |
|---|---|---|---|
| `SEARCH("";"abc")`, `SEARCH("a";"")` | `#VALUE!` | silent | error: an empty search text is found nowhere |
| `SEARCH("a";"abc";0)`, `…;4)` | `Err:502`, `#VALUE!` | `Start ≥ 1` | error either side of the text, where `FIND` clamps |
| `MATCH(25;[.A1:.A6];)`, `VLOOKUP(25;[.A1:.B6];2;)`, `LEFT("abcdef";)`, `LOG(8;)`, `WEEKDAY(d;)`, `DB(…;)`, `DDB(…;)`, `PERCENTRANK(…;)`, `SUBSTITUTE("a-b";"-";"+";)`, `FIND("b";"abc";)`, `NORMDIST(3;1;2;)` (measured 2026-12-22, `sheet/tests/data/answers/`) | `#N/A`, `#N/A`, `""`, an error for the next eight but the last, the density | "It is syntactically legitimate to provide empty parameters", and the meaning is open | as measured, and Excel's answers: an argument written and left empty is a zero, and only one that is not there has its default. The functions §6 gives an empty parameter a meaning (`CEILING`, `NETWORKDAYS`, …) keep it, and `FIXED`, `WEEKNUM` and `BASE` take the default, as measured |
| `FIND("";"abc")` | `#VALUE!` | silent | **not yet decided**: this build answers 1 (an empty text is found at the start), older than §4.1 and left as it is |
| `SEARCH("p*e";"apple")`, `SEARCH("e*";"apple")` | 2, 5 | silent on what a pattern must cover | a pattern matches a *stretch* of the text, leftmost start first — not anchored at both ends as a criterion is |
| `CONCATENATE("a";1;TRUE())` | `a11` | §6.3.14: a true Logical is `"TRUE"` | **the spec**: `a1TRUE`, as `&` already gives |
| `IFERROR([.C9];1)` (empty) | 0 | "return X" | X, reduced as `IF` reduces a branch |
| `ROUNDDOWN(4.35*100;0)`, `ROUNDUP(0.1+0.2;1)`, `QUOTIENT(0.3;0.1)` | 435, 0.3, 3 | silent | the scaled value is read to **fifteen significant digits** before it is stepped — `434.99999999999994` is 435 — and a difference in the fifteenth digit still counts (`ROUNDUP(1.00000000000001)` is 2). LibreOffice's `ROUND`, `TRUNC` and `INT` do the same (`ROUND(0.285;2)` is 0.29, `TRUNC(4.35*100)` 435) |
| `MOD(1E17;3)`, `MOD(1E16;3)`, `MOD(1E300;7)`; `MOD(1E15;3)` (measured 2026-12-30, 26.8) | 0, 0, 0; 1 | "the remainder when one number is divided by another" | **the spec**: 1 each time. Two whole numbers have their exact remainder |
| `MOD(1;0.1)`, `MOD(0.3;0.1)`, `MOD(-0.3;0.1)`, `MOD(1000000.1;0.1)`, `MOD(3.00000000000001;1)`; `MOD(3.0000000000001;1)` (measured 2026-12-30, 26.8) | 0 for the first five; 9.99E-14 | silent | with a fraction, a number within 2⁻⁴⁸ of itself of a multiple is that multiple, and the remainder 0 (`value::nearly`) |
| `MOD(-5;1E20)`, `MOD(-1E-20;1)` (measured 2026-12-30, 26.8) | `#VALUE!` | the sign of the divisor | **the spec**, as near as a number can be stored: 1E20 and 1 |
| `SUM(1;1E100;1;-1E100)`; `SUM(1E16;1;-1E16)`, `SUM(1E15;0.1;-1E15)`, `SUM(0.1;0.2;-0.3)`, `AVERAGE` and `SUMPRODUCT` of the last two; `SUM(1E308;1E308;-1E308)` (measured 2026-12-30, 26.8) | 2; 0; 1E+308 | the sum | what an addition rounds off is carried along here too (`value::sum`), so 2 as measured. The oracle then takes a total that is small beside its last number for 0; **the spec** here: 1, and 0.1 or 2.8E-17 as stored. A total past the largest number on the way is `#NUM!` |
| `MROUND(-10;3)`, `MROUND(10;-3)`, `MROUND(5;0)` | -9, 9, 0 | no sign constraint | the nearest multiple whatever the signs; a multiple of zero is zero |
| `MROUND(-7.5;-5)` | -10 (a tie away from zero) | "the greater one" | **the spec**: -5 |
| `QUOTIENT(1;0)` | `Err:502` | `B ≠ 0` | `#DIV/0!` |
| `MROUND(15.5;)`, `MROUND(;3)`, `QUOTIENT(7;)`, `IFERROR(;"A")`, `IFNA(;"A")` | `Err:502`, `Err:518` | no defaults | `#VALUE!`: a required parameter left empty is not a zero |
| `IFNA(NA();)`, `IFERROR(1;)` | 0, 1 | silent | an empty Alternative is 0, as an empty `IF` branch is |
| `ROUNDUP(8.234567890134;11)` | 8.23456789013 | "round away from zero" | **the spec** (and Excel): 8.23456789014 |
| `LARGE(…;1.5)`, `LARGE(…;0.2)`, `SMALL(…;1.9)` | 2nd largest, largest, smallest | `ROUNDUP(N;0)=N`, `ROUNDDOWN(N;0)=N` | each constraint applied as the rounding it names: `LARGE` ceils `N`, `SMALL` floors it |
| `LARGE(…;"2")` | `Err:504` | §6.3.5 converts text | **the spec**: `"2"` is 2 |
| `MEDIAN`, `LARGE`, `SMALL` over no numbers | `#VALUE!` | silent | `#VALUE!` (not `AVERAGE`'s `#DIV/0!`) |
| `RANK(7;…)` (absent), `RANK(30;[text only])` | `#N/A`, `#VALUE!` | "an Error" | `#N/A` for a value not in the data, compared exactly; `#VALUE!` for data with no numbers |
| `SUMIFS(…;[.A1:.A6];…)` against a 7-row range, `SUMIFS(5;…)`, `SUMIFS(R;R1)` | `Err:502`, `Err:511` | "an Error" | `#VALUE!` for ranges of different shapes (the summed one included), a constant where a range belongs, and a range without its criterion |
| `SUMIF`, `SUMIFS`, `AVERAGEIF`, `AVERAGEIFS` with `#DIV/0!` in a matched cell of the summed range (measured 2026-11-09, 26.8.2.2) | `#DIV/0!` | "the values of type Number", silent on errors; §6.3.7 keeps errors in a number sequence | the error; one in a cell that did not match is skipped |
| `COM.MICROSOFT.MAXIFS`, `COM.MICROSOFT.MINIFS` (measured 2026-11-09, 26.8.2.2) | 0 when nothing matches; text is skipped, a matched error is the answer, and a typed `TRUE` counts as 1 — saved back as the number 1, since the oracle has no logical type; `Err:502` for ranges of different shapes or a constant range, `Err:511` for a range without its criterion | not Part 4 | as measured, with `SUMIFS`' `#VALUE!` for both refusals, and a logical left out as `MIN` and `SUMIFS` leave it (§6.3.7: a distinct logical is not in a number sequence; one read from the oracle's file is a number already); a bare `MAXIFS(…)` is `#NAME?` to the oracle, so these are the only spellings |
| `WEEKNUM(DATE(2026;12;31))`, `WEEKNUM(DATE(2026;12;28);2)` | 1, 1 | "the week containing January 1 is the first week" | week 1 — the days of late December that share a week with the *next* January 1 belong to it, read literally (Excel says 53) |
| `WEEKNUM(…;0)`, `WEEKNUM(…;3)` | `Err:502` | `Mode` in {1, 2, 11…17, 21, 150} | `#NUM!`, as `WEEKDAY`'s bad type already is; a fractional mode truncates |
| `DATE(32767;12;31)`, `DATEVALUE("32767-12-31")`, `EDATE(1;120000)` (measured 2026-12-21, 26.8) | 11274306, 11274306, 3652426 | §7.4 asks only for 1583–9999 | as measured: a date runs to year 32767, and so does text read as a date (`DAY("32767-12-31")`) |
| `DATE(32768;1;1)`, `DATE(-1;1;1)`, `EDATE(1;1E18)`, `EDATE(1;-1E18)`, `EDATE(1;380000)`, `EOMONTH(1;9E18)`, `DATE(2000;9E18;1)`, `DATE(2000;1;9E18)`, `DATE(1E15;1;1)` | `Err:502` | implementation-defined | `#NUM!`: no date outside years −32768 to 32767 (`date::YEARS`, which `YEAR` clamps to there), however it is reached; text naming such a date (`DATEVALUE("32768-01-01")`, also `Err:502`) is no date, so `#VALUE!` where a number is wanted |
| `DATE(2000;1;32768)`, `DATE(2000;32768;1)`, `DATE(32767;12;32)`, `EOMONTH(1;390000)` | `Err:502`, `Err:502`, 32767-12-31, 11870382 | `DATE` rolls over | **the spec**: the oracle holds a month or a day in 16 bits and clamps or overflows at the edge; here they roll over to the date they name, and a date past 32767 is `#NUM!` whichever function reaches it |
| `WORKDAY(D;N;H;Workdays)` | `Err:504` — no fourth parameter | §6.10.23 defines it | **the spec**: the fourth parameter works as `NETWORKDAYS`' does (which LibreOffice does accept) |
| `NETWORKDAYS(…;;[6 cells])`, `NETWORKDAYS(…;…;[text in it])` | `Err:502` | seven flags, Sunday first | `#VALUE!` unless there are exactly seven numbers or logicals |
| `NETWORKDAYS(…;[.A1:.A2])` (text holidays), `WORKDAY(…;1;"2026-12-25")` | ignored; a date | DateSequence | text inside a range is nothing; a text argument is a date, as any DateParam is |
| `CEILING(-2.5;2)`, `FLOOR(2.5;-2)`, `CEILING(-2.5;2;1)` | `Err:502` | "shall have the same sign" | `#NUM!`, whatever the Mode — the domain error, and what Excel's own `CEILING` answers to the same refusal |
| `CEILING(;2)`, `CEILING([empty];2)` | 0 | "if … N … is zero, the result is zero" | 0: an empty N is a zero here, unlike `MROUND`'s, because the oracle says so |
| `CEILING(-2.5;;1)`, `FLOOR(-2.5;;1)` | -3, -2 | Mode ≠ 0 rounds the magnitude | as specified; an empty Significance is still ±1 with N's sign, and `CEILING(2.5;;)` is 3 |
| `COM.MICROSOFT.CEILING(-2.5;2)`, `COM.MICROSOFT.FLOOR(-2.5;2)` | -2, -4 | not Part 4 | the name LibreOffice writes Excel's two-parameter functions under; implemented as Excel's, and `CEILING` is not them |
| `SUBTOTAL(9;[.B1:.B7];[.G1:.G4])` | the sum over both | one `Sequence` | several references, as Excel allows |
| `SUBTOTAL(9;5;"7")`, `SUBTOTAL(2;[.B1:.B7]*1)` | `#VALUE!` | NumberSequence | `#VALUE!`: a sequence that is not a reference |
| `SUBTOTAL(0;…)`, `(12;…)`, `(100;…)`, `(112;…)`, `(;…)` | `Err:502` | Table 28 | `#VALUE!`; `9.7` and `"9"` are 9, truncated and converted |
| `SUBTOTAL(9;[.G1:.G4])` over a `SUM` in a filtered row and a plain number in a collapsed one | skips the first, counts the second | rows hidden by filter, and by collapse for 101–111 | as specified; a hidden *row* is hidden in every column of a rectangle, and a hidden column hides nothing |
| `SUBTOTAL(9;…)` over `=1+SUBTOTAL(…)`, `=IF(1;COM.MICROSOFT.AGGREGATE(…))` (measured 2026-12-05, 26.8) | skips both | "SUBTOTAL … in the range" | as measured: a cell whose formula calls `SUBTOTAL` or `AGGREGATE` anywhere is skipped |
| `COM.MICROSOFT.AGGREGATE(F;O;R…)` (measured 2026-12-05, 26.8) — the name the oracle reads and writes; a bare `AGGREGATE(…)` is `#NAME?` there | functions 1–13 `AVERAGE` `COUNT` `COUNTA` `MAX` `MIN` `PRODUCT` `STDEV.S` `STDEV.P` `SUM` `VAR.S` `VAR.P` `MEDIAN` `MODE.SNGL` over every further argument; 14–19 `LARGE` `SMALL` `PERCENTILE.INC` `QUARTILE.INC` `PERCENTILE.EXC` `QUARTILE.EXC` over exactly one array and a `k` | not Part 4 | as measured, each function as this build's own of that name already answers (`LARGE` ceils `k`, a `k` out of range is `#VALUE!` for 14–15 and `#NUM!` for 16–19, `MEDIAN`/`LARGE` of nothing `#VALUE!`, `MODE` without a repeat `#VALUE!`) |
| the option `O`: 0–7, or empty | bit 1 skips hidden rows, bit 2 skips errors, and 0–3 skip a cell whose formula calls `SUBTOTAL` or `AGGREGATE` | not Part 4 | as measured. "Hidden" is a filtered row *and* a row hidden by hand, and with bit 1 clear neither is skipped — unlike `SUBTOTAL`, which always skips a filtered row. An empty option is 0 |
| an error `AGGREGATE` does not skip | the answer, except to `COUNT` (never counts it) and `COUNTA` (counts it) | not Part 4 | as measured; with bit 2 an error argument such as `1/0` is skipped too |
| `AGGREGATE(9;4;{1;2;3})`, `(9;6;[.B9:.B14]/([.B9:.B14]>5))`, `(15;6;…/(…>5);1)`, `(9;4;5)` | 6, the sum of the values over 5, the smallest of them, 5 | not Part 4 | as measured: an array or a number is a sequence for every function, not only 14–19, and bit 2 is how a formula filters with errors; a hidden row means nothing to a computed array |
| `AGGREGATE(9;4;[.B9:.B14];"x")`, `(14;4;[.B9:.B14];[.B8])` over a text cell, `(14;0;R1;R2;1)`, `(14;4;R)` | `#VALUE!`, `#VALUE!`, `Err:504`, `Err:511` | not Part 4 | `#VALUE!` for all: a text argument, a text `k`, a second array, a missing `k` |
| `AGGREGATE(14;4;[.B9:.B14];"2")` | `Err:504` | §6.3.5 converts text | **the spec**, as for `LARGE`: `"2"` is 2 |
| `AGGREGATE(0;…)`, `(20;…)`, `(9;8;…)`, `(9;-1;…)`, `(1/0;…)`; `(9.7;4.9;…)`, `("9";"4";…)` | `Err:502`; as `(9;4;…)` | not Part 4 | `#VALUE!`; truncated and converted, as `SUBTOTAL`'s function number is |
| `AGGREGATE(6;4;[empty])`, `PRODUCT([empty])`, `SUBTOTAL(6;[empty])`, `AGGREGATE(4;4;[empty])` | 0, 0, 0, 0 | §6.16.47 silent | `PRODUCT` of no numbers is 0 everywhere, as the oracle and Excel answer, not the empty product's 1 |
| `AGGREGATE(9;0;[.B9:.B14])` over a typed `TRUE` | counts it as 1 | §6.3.7: a logical is not in a number sequence | a logical in a reference is skipped, as in `SUM`; the oracle has no logical type, so its `TRUE` is the number 1. In an array it is the number it is (`AGGREGATE(9;4;[.B9:.B14]>5)` is 3) |
| `SUMPRODUCT([.B1:.B4]*[.F1:.F3])` | 60: the overlap, summed | §3.3 2.2.2: the larger shape, `#N/A` where the shorter array has nothing (Note 8) | **the spec**: `#N/A` |
| `SUMPRODUCT([.B1:.B4]>15)`, `SUMPRODUCT(([.A1:.A7]="apple");[.B1:.B7])` | 3, 70 | "the products of the matrix elements" | a logical element is 1 or 0 (Excel's is 0, which is why its users write `--`) |
| `SUMPRODUCT([.B1:.B7];[.F1:.F7])` over a text, `SUMPRODUCT("2";3)` | the text is 0 | silent | an element that is not a number or a logical is 0, a text argument too — and an *operator* given that text is still `#VALUE!` (`[.B5]*1`) |
| `SUMPRODUCT(LEN([.A1:.A4]))`, `SUMPRODUCT(IF([.B1:.B4]>15;1;0))`, `SUMPRODUCT(COUNTIF([.A1:.A7];[.A1:.A2]))` | 18, 3, 5 | §3.3 2.2: a function given an array where it expects a scalar is iterated | as specified; which parameters expect one value is read off each function's `Syntax:` line |
| `SUMPRODUCT(([.A1:.A7]="apple")*1)` | 3, or 4 with `table:case-sensitive="false"` | §3.4 HOST-CASE-SENSITIVE | this build compares case-insensitively; ODF's default for the attribute is `true`, so the oracle compares a document that does not say so case-sensitively — a divergence older than `SUMPRODUCT`, and every comparison has it |
| `PPMT(0.0375/12;300;300;-280000)`, `FV(0.0025;120;-250)`, `PV(0.04/12;240;-1500)`, `RATE(48;-450;18000)` | wrong from the 13th digit (`RATE` from the 12th: its iteration stops early) | the equation | this build's, which fifty-digit decimal arithmetic over the same doubles agrees with to the 16th digit; `NPER` was the one the oracle had right, and now this build does too (`ln_1p`) — `sheet/tests/function_samples.rs` names the four |
| `IPMT(0.1;1.5;3;8000)`, `IPMT(…;0;…)`, `IPMT(…;4;3;…)` | -682.03299535915, `Err:502` | `0 < Period < Nper` | a fractional period is the balance part-way through; outside `1..=Nper` is `#NUM!` |
| `IPMT(0.1/12;36;36;8000)`, `IPMT(0.06/52;30;208;8000;0;1)` | -2.13336774835317, -8.06341136318208 | — | **exact**: rational arithmetic over the same doubles gives -2.1333677483528916… and -8.0634113631819843…, which this build matches to the last digit or two and the oracle misses from the twelfth; the last periods of a loan are a small difference of large terms |
| `ADDRESS(1;1;6)`, `ADDRESS(1;1;9)` | `A$1`, `#VALUE!` | `1 ≤ Abs ≤ 4` | 5…8 read as 1…4, anything else `#VALUE!` |
| `ADDRESS(…;"My Sheet")`, `"Sheet-1"`, `"1abc"`, `"a.b"`, `5` vs `"Ä"`, `"A_b"` | quoted, unquoted | silent | quoted (with `''` for a quote) unless the name is letters, digits and `_` not starting with a digit — so the text reads back as a reference |
| `MATCH(TRUE();INDEX([.B1:.B7]>15;0);0)`, `MATCH(60;[.B1:.B4]*2;0)`, `SUMPRODUCT(INDEX([.B1:.B4]*2;0;1))` (measured 2026-11-22, 26.8.3.1) | 2, 3, 200; `MATCH` over a two-column array `Err:504`; `INDEX` past the array's end `#REF!`; `INDEX([.B1:.B4]*2;3)` in a plain formula `#VALUE!` | §6.14.9: `MATCH`'s region is ForceArray; §6.14.6 | as measured: an expression in `MATCH`'s region is the array it evaluates to, and inside one `INDEX`'s zero row or column is the whole of it; `#VALUE!` for the two-column region, as for a two-column range |
| `SUMPRODUCT(SUM([.A1:.A4]*2))`, `SUMPRODUCT(MAX([.A1:.A4]*[.B1:.B4]))` over 1–4 and 10–40 (measured 2026-12-05, 26.8) | 20, 160 | §6.3.4: ForceArray puts "the argument's expression" in array mode, and "no implied intersection is performed" | as measured: array mode reaches every call inside, so a sequence argument that computes something is the whole array; a cell the expression reads is evaluated plainly |
| `MAX([.B1]:INDEX([.B1:.B7];4))`, `SUM(INDEX([.B1:.B7];0))`, `ROWS(INDEX([.A1:.C7];0;2))`, `ISREF(INDEX([.B1:.B7];2))`, `INDEX([.B1:.B7];9):[.B1]` (measured 2026-11-22) | 40, 135, 7, TRUE, `#REF!` | §6.14.6: a zero row or column returns the whole column or row | as measured: over a reference `INDEX` is a reference — an end of `:`, a sequence taken whole — and `:` says the error of an end that failed |
| `OFFSET([.B1];-1;0)`, `OFFSET([.B1];0;0;0)`, `SUM(OFFSET([.B4];0;0;-2))` (measured 2026-11-22) | `Err:502` | "shall be in a valid range"; `NewHeight > 0` | `#REF!`: a reference that cannot exist, as Excel answers |
| `INDIRECT("Other!A1")`, `("'My Sheet'!A1")`, `("b3")`, `("total")`, `("R[1]C[1]";FALSE())` | the cell, the cell, B3, the named range, relative to the formula's cell | "should be able to parse both" separators | as measured; `INDIRECT("nonsense")`, `("")`, `(5)`, an A1 text in R1C1 mode and the reverse are `#REF!` |
| `COM.MICROSOFT.CONCAT(1;TRUE();"")` (measured 2026-11-22) | `11` | not Part 4 | `1TRUE`: the oracle has no logical type, so its `TRUE` is the number 1; this build keeps a logical and spells it as Excel does |
| `COM.MICROSOFT.XLOOKUP(…;…;…;;3)`, `COM.MICROSOFT.XMATCH(…;…;0;3)` | `#N/A`, `Err:504` | not Part 4 | `#VALUE!` for both: a mode that is none of Excel's is a bad parameter |
| `COM.MICROSOFT.XLOOKUP("pear";[.A1:.A7];[.B1:.B7];"n";0;-2)` over unsorted data | `n` | not Part 4 | a binary search (±2) promises sorted data; this build searches it in order, which finds what a binary search finds on sorted data and `pear` here |
| `ISEVEN([empty cell])` (measured 2026-11-22) | `Err:504` | §6.3.5: an empty cell is 0 | **the spec**: TRUE, as Excel answers |
| `CHAR(169)`, `CODE("€")` under a UTF-8 system | an invalid byte, 226 (the first UTF-8 byte) | §6.20.3 Note 1: a system code page or Unicode | Unicode code points: `©`, 8364 — the same on every system, and `CODE(CHAR(N))` = N for 1 to 255 |
| `FORMULA([.A1])` without a formula, `ERROR.TYPE(5)` | `#N/A`, `#N/A` | "shall contain a formula"; a non-error "returns an Error" | as measured |
| `TEXT(0.5;"# ?/?")`, `TEXT(1.5625;"[h]:mm")`, `TEXT(12345;"0.00E+00")`, `TEXT(1500;"0.0,")` (measured 2026-11-22 and 2026-12-23) | ` 1/2`, `37:30`, `1.23E+04`, `1.5` | "implementation-defined meaning" | as measured (`sheet/tests/data/answers/words.txt`). A digit `0` in a fraction is read as `?`: `TEXT(3;"0 0/0")` is `3` and blanks, where the oracle says `3 0/1`. A code no part spells — `h:[mm]`, `# ?/?%` — is `#VALUE!`, since a different number would be wrong |
| `ARABIC("IIX")`, `("VX")`, `("MMMM")`, `("IXX")`, `(" XIV")`, `(12)`; `("IIII")`, `("VIV")`, `("IC")`, `("")` (measured 2027-01-02, 26.8, the pinned image) | `Err:502`; 4, 9, 99, 0 | "shall contain Roman numerals, or an empty string" | as measured, with `#VALUE!`. Read from the left in steps, each a numeral or a pair whose first is subtracted from a larger second, a step is worth less than what is still open: 4000 at the start, and after each step the lesser of what it leaves of that and its own bound, which is four times an `I`, `X`, `C` or `M`, the value of a `V`, `L` or `D`, and the subtracted numeral of a pair. A pair of a numeral and its double (`VX`) is refused. That rule and the oracle agree on all 137,256 texts of one to six numerals, 2,233 of them accepted, and wherever it accepts, the value is §6.19.2's |
| `LEGACY.NORMSINV(0)`, `(1)`, `(-0.1)` (measured 2026-11-22, 26.8.3.1) | `#VALUE!`, `#VALUE!`, `Err:502` | `0 < P < 1` | `#NUM!` for all three: one constraint, one domain error |
| `COM.MICROSOFT.NORM.S.DIST(1)`, `COM.MICROSOFT.GAMMA.DIST(2;3;2)` | `Err:511` | not Part 4 | `#VALUE!`: Excel's `Cumulative` is required, and a missing argument is `#VALUE!` everywhere here |
| `COM.MICROSOFT.GAMMA.DIST(-1;3;2;…)`, `(…;0;…)`, `(…;…;0;…)` | `Err:502` | not Part 4 (§6.18.31's `GAMMADIST` answers 0 for a negative X) | `#NUM!`: Excel's function, as its oracle measures it |
| `COM.MICROSOFT.GAMMA.DIST(0;0.5;1;FALSE())` | `#DIV/0!` | the density divides by zero at 0 when α < 1 | `#DIV/0!` |
| `FIXED(5;16)`, `FIXED(5;-16)` | `Err:502`; ±15 places are spelled | Constraints: None | `#NUM!` past fifteen places either way: a double holds no more |
| `FIXED(1234.5;-1.9)` | `1,200` | "rounded towards 0 as an integer" | **the spec**: D is -1, `1,230` |
| `FIXED(1.005;2)`, beside `ROUND(1.005;2)` | `1.00`, 1.01 | "Rounds value N to D decimal places" | **the spec**: `ROUND`'s rounding of the shown value, `1.01` |
| `FIXED(-1234567.891;2)` in a document whose default language is `de-DE` | `-1,234,567.89` — the user interface's locale | "using locale-specific settings" | **the spec**, read as the document's locale: `-1.234.567,89` |

**Where the fifteen-digit read stops.** It is not applied to every magnitude. A series
`10^k·(1−4E−16)`, whose sixteenth digit always rounds the value up to `10^k`, snaps in
`ROUNDDOWN` for every `k` from 0 to 11 and for every `m·10^11` up to `9·10^11`, and not at
`10^12` or above; `ROUND(2^52+1;0)` is 4503599627370497 (a 16-digit integer is left alone),
and `ROUNDDOWN(123456789012345+0.67)` is 123456789012345. Between `10^11` and `10^15` the
answer depends on the oracle's own binary steps rather than on digits — `9.5E11·(1−4E−16)`
snaps going down and `9.5E11·(1+6E−16)` does not snap going up, `2E12` the other way round —
so no rule written in digits reproduces it, and this build reads to fifteen digits **below
`10^11` only** (`math::shown`). Two divergences are left named rather than chased:
`ROUNDUP(8.06-8;2)` is 0.06 there, a coarser tidy than fifteen digits of
`6.0000000000000497` (`8.06-8=0.06` is still FALSE there, so it is not the subtraction), and
a fixture written with regular expressions on (`SEARCH("Gewinn|Promotion|Replay";…)` in
LibreOffice's own `search.fods`) reads `|` as a character here, by `wildcard.rs`'s decision.

### 4.2 Moving a sub-expression into its own cell — `MEASURED` (2026-10-12, LibreOffice 26.8.1.1)

`doc/formula-workbench.md`'s *extract* replaces a sub-expression `S` of a formula `W(S)` with a
reference to a new cell holding `=S`. This measures when `W([.helper])` means something other
than `W(S)`. Method as §4.1 (one flat document, no cached values, wildcards on): each row holds
`W(S)` inline, the helper `=S` in the same row, `W` over that helper, and `W` over a second
helper a hundred rows below; the same file recalculated by this build beside it. `J1` is
empty, `H1:H40` holds 10, 20, … 400.

| `S` | `W` | inline | helper shows | `W(helper)` | this build, `W(helper)` |
|---|---|---|---|---|---|
| `[.J1]`, `IF(1;[.J1];0)` (empty) | `ISBLANK(S)` | TRUE | 0 | FALSE | FALSE |
| ″ | `COUNTBLANK([.J1])` | 1 | 0 | 0 | 0 |
| ″ | `S&"x"` | `x` | 0 | `0x` | `0x` |
| ″ | `COUNT(S)`, `COUNTA(S)` | 0, 0 | 0 | 1, 1 | 1, 1 |
| ″ | `S=""` | TRUE | 0 | **TRUE** | FALSE |
| ″ | `ISNUMBER(S)` | FALSE | 0 | **FALSE** | TRUE |
| `1>0` | `SUM(S)`, `COUNT(S)` | 1, 1 | TRUE | 1, 1 | **0, 0** |
| `"3"`, `"3"&""` | `SUM(S)` | `#VALUE!` | `3` | 0 | 0 (inline: **3**) |
| `"3"` | `AVERAGE(S;1)`, `COUNT(S)` | `#VALUE!`, 1 | `3` | 1, 0 | 1, 0 (inline: **2**, 1) |
| `"3"` | `S+0` | 3 | `3` | 3 | 3 |
| `""` | `ISBLANK(S)`, `COUNTA(S)` | FALSE, 1 | (no value type) | FALSE, 1 | FALSE, 1 |
| `1/0`, `NA()` | `IFERROR(S;5)`, `ISNA(S)` | 5, TRUE | the error | 5, TRUE | 5, TRUE |
| `[.H1:.H40]` (at row 22) | `S*2` | 440 | 220 | 440; far row `#VALUE!` | the same |
| ″ | `SUM(S)`, `ROWS(S)` | 8200, 40 | 230 | 230, 1; far row `#VALUE!`, 1 | the same |
| `ROW()` (at row 25) | `S*1` | 25 | 25 | 25; far row 125 | the same |
| `DATE(2026;1;1)` | `S&""` | `46023` | a *date* | `46023` | `46023` (helper a plain number) |

What it settles, each one also the spec's reading:

- **An empty value does not survive a cell.** A formula whose result is an empty cell's value
  stores 0, and every function that can tell empty from 0 changes its answer (§4.7). Both
  implementations agree on six of the eight; the two they do not are below.
- **A value given directly is not a value read through a reference** for a sequence parameter:
  §6.3.7 converts a direct Text or Logical as a Number, and drops a referenced Text — and a
  referenced Logical too, where Logical is a distinct type, as in this build (§8.2). So `"3"`
  and `1>0` change meaning when moved out of `SUM`/`COUNT`/`AVERAGE`'s arguments, in both
  implementations for text, and in this build for logicals.
- **A range is not a value.** In a cell it is an implied intersection (§6.3.3) — the same row
  gives one element and any other row `#VALUE!` — and as an argument that wants a reference
  (`SUM`, `ROWS`) it is lost even in the same row.
- **A position-dependent call moves with its cell**: `ROW()` with no argument answers the
  helper's row. A relative *reference* does not, because `formula::shift` re-aims it.
- Errors move unchanged, and so does a number (a helper's cached value is the same double).

Found in passing, not decided here and recorded so they are not lost:

- LibreOffice gives a formula cell whose result is empty a third state: it *shows* 0 and
  `ISBLANK` is FALSE, but `=""` is TRUE and `ISNUMBER` FALSE. This build stores 0 and reads it
  as 0.
- `COUNT(IF(1;[.J1];0))` is 0 there and 1 here: an empty value passed directly.

### 4.3 A reference across sheets — `MEASURED` (2026-12-05, LibreOffice 26.8)

Part 4 §4.8 lets a range's two ends name different sheets: the cuboid of the same rectangle on
every sheet from the first to the last, spelled `[$Jan.A1:$Mar.B2]` in a document
(`=SUM(Jan:Mar!A1:B2)` in Excel). Measured through UNO over three sheets `Jan`, `Feb`, `Mar`
holding numbers, text and empty cells in `A1:B2`:

| Formula | LibreOffice | The spec | This build |
|---|---|---|---|
| `SUM`, `COUNT`, `COUNTA`, `COUNTBLANK`, `AVERAGE`, `AVERAGEA`, `MAX`, `MIN`, `PRODUCT`, `SUMSQ`, `LARGE`, `MEDIAN`, `STDEV`, `VAR`, `SUBTOTAL` over a cuboid | every sheet's cells, as one sequence | §4.8: a reference to every cell of the cuboid | as measured |
| `COUNTIF`, `SUMIF`, `SUMPRODUCT`, `VLOOKUP`, `MATCH` over one; `COUNTIFS` | `Err:504`; `Err:502` | silent | `#VALUE!` |
| `INDEX` over one | `#REF!` | §6.14.6 takes one area | `#REF!` |
| a cuboid where one value is wanted (`=[$Jan.A1:$Mar.A1]+1`) | `#VALUE!` | as for any range | `#VALUE!` |
| `ROWS`, `COLUMNS` | rows × sheets (6 for `A1:B2` over three sheets) | §6.13.30: "the number of rows in a given range" | **the spec**: 2 |
| `SHEETS` | 3 | §6.13.32: "the number of sheets in the given reference" | 3 |
| `[$Mar.A1:$Jan.A1]` | the same as `Jan` to `Mar` | silent | as measured |
| a sheet inserted or moved between the ends | counted: the ends are positions | silent | as measured |
| renaming an end sheet | the formula names the new name | — | as measured |
| inserting rows on any one sheet | the reference does not move | — | as measured |
| deleting an end sheet | the range narrows to the next sheet inward, `[$Jan.A1:$Feb.A1]` without `Jan` to `[$Feb.A1:$Feb.A1]`, the ends put in order; a reference to the deleted sheet alone becomes `#REF!` | — | as measured, the ends kept in the order written, and one sheet left spelled `[$Feb.A1:.A1]`; a reference to the deleted sheet alone is left naming it, so undo or a sheet of that name mends it, and it recalculates to `#REF!` |
| `~` between two cuboids, or a cuboid and an area | the list of both (§4.7) | §6.4.13 | as measured |

### 4.4 Array formulas — `MEASURED` (2026-12-05, LibreOffice 26.8)

An array formula is a formula whose result fills a rectangle: `table:number-matrix-columns-spanned`
and `table:number-matrix-rows-spanned` on the cell holding it (rng:16102), the span's other cells
carrying their element of the result as an ordinary value with no formula. Part 4 §3.3 2.2 gives
array mode its rules; this measures what LibreOffice does with them, through UNO's
`setArrayFormula` and a flat save, over A1:A4 = 1–4 and B1:B4 = 10–40:

| Formula, over its span | LibreOffice | This build |
|---|---|---|
| `[.A1:.A4]*[.B1:.B4]` over C1:C4 | 10, 40, 90, 160 | as measured |
| `SUM([.A1:.A4]*[.B1:.B4])`, one cell | 300 — a plain formula there is 10, the row's own product | as measured |
| `SUM(IF([.A1:.A4]>2;[.B1:.B4];0))`, `MAX(IF(…>2;[.B1:.B4]))`, `MIN(…)` | 70, 40, 30: IF without its else is FALSE, which the sequence skips | as measured |
| `SUM(IF(…;"a";1))`, `COUNT(…)`, `COUNTA(…)` | 2, 2, 4: text in an array is skipped as text in a range is | as measured |
| `AVERAGE(IF([.A1:.A4]>2;[.B1:.B4];""))` | 35 | as measured |
| `INDEX([.B1:.B4];MATCH(1;([.A1:.A4]=3)*([.B1:.B4]=30);0))` | 30 | as measured |
| `[.A1:.A2]*2` over three rows | 2, 4, `#N/A` — §3.3 2.2.3: a place the result does not reach | as measured |
| `5` over two by two; `[.A1:.A2]` over a row of two | 5 in every cell; 1 and 1 — a single row or column repeats | as measured |
| `[.A1:.A5]` with A5 empty | the last cell stores 0 and shows nothing | stores 0 and shows it, as it does any formula's empty result |
| `TEXTJOIN(",";1;IF([.A1:.A4]>2;[.C1:.C4];""))` with C3 = 5, C4 empty | `5` | `5,0`: an empty cell `IF` passes on inside an array is 0 here (`array.rs`'s `literal`) |
| `SUM([.A1:.A4]*{1;2;3;4})` | 100 — a column times a row is every product of the two | as measured (§4.5) |
| `SUM([.A1:.A4]>2)`, `COUNT(…)`, `AVERAGE(…)`, `SUMPRODUCT(…)`, `PRODUCT([.A1:.A4]>0)` | 2, 4, 0.5, 2, 1: a logical value in an array is the number it is, where in a range it is skipped | as measured |
| `IF([.A1:.A4]>2;[.A1:.A4])` over A-rows; `COUNTA(…)`, `COUNT(…)`, `COUNTBLANK(…)`, `SUM(…*1)` of it | FALSE, FALSE, 3, 4; 2, 2, 2, 7 — the FALSE of an `IF` with no else is an empty element shown as FALSE, unlike every other logical value in an array | an empty element: the counts and sums as measured, the span showing 0 where the oracle shows FALSE |
| the file | the anchor writes both spans, `1` and `1` for one cell — without them a one-cell array is a plain formula — and the formula; each other cell is a plain value cell, an error one `calcext:value-type="error"` | the spans from the model, both always; the other cells as every value cell |

LibreOffice refuses to change part of an array ("You cannot change only part of an array"); so
does this build — a value or formula in any of its cells, a sort, an insert or delete of rows or
columns across the sheet holding it — and clearing all of its cells removes it. Entering one is
not offered (`doc/not-doing.md`).

### 4.5 Inline arrays — `MEASURED` (2026-12-05, LibreOffice 26.8)

Part 4 §5.13: `{1;2|3;4}`, `;` between the columns of a row and `|` between rows, every row as
long as the first, "with constant values for each expression"; an evaluator that cannot support
a use "should compute an Error value". Measured through UNO's `setFormula` and a flat save, over
A1:A4 = 1–4:

| Formula | LibreOffice | This build |
|---|---|---|
| `SUM({1;2\|3;4})`, `SUM({1;2;3})`, `SUM({1\|2\|3})`, `SUM({-1;2})` | 10, 6, 6, 1 | as measured |
| `{-1;+2;3%}`, `{1;"a";TRUE()}`, `{#N/A}`, `{1+1}`, `{(1)}`, `{[.A1]}` | Err:539, "unsupported inline array content" — anything but a number, a sign before one, a string or a bare `TRUE`/`FALSE` | `#VALUE!` for the whole array |
| `ISLOGICAL({TRUE})`, `SUM({TRUE;1})` | TRUE, 2; written in the file as `{TRUE}`, the only place it writes a logical value bare | read as the logical value inside an array only; written as read |
| `SUM({1;2\|3})` | Err:539 | refused as a syntax error on entry |
| `{}`, `{1;;2}` | rewritten as `{#N/A}`, `{1;#N/A;2}` | refused as a syntax error |
| `{1;2\|3;4}`, `{1;2}+1`, `ISNUMBER({1;"a"})`, `CONCATENATE({"a";"b"})` in a plain cell | 1, 2, TRUE, `a`: the top-left element | as measured |
| `SUM({1;2}*{3;4})`, `SUM(-{1;2})`, `SUM({1;2}%)`, `SUM({1;2}*[.A1])` | 11, −3, 0.03, 3: in a plain cell too an operator over an array goes element by element | as measured |
| `SUM(COUNTIF([.A1:.A4];{">1";">3"}))`, `SUM(LEN({"a";"bb"}))`, `SUM(IF({1;0};5;7))`, `SUM(VLOOKUP({1;2};[.A1:.A4];1;0))` | 4, 3, 12, 3: a parameter that takes one value, given an array, is called once per element and the call is that array | as measured |
| `SUM({1;2}*[.A1:.A4])` in row 4; the same in row 5 | 12; `#VALUE!` — a range beside the array is still read at the formula's row | as measured |
| `SUM(LEN([.B1:.B2]))` in a plain cell | `#VALUE!` — a range is not iterated outside array mode | as measured |
| `SUM({1;2}>1)`, `SUM({TRUE;TRUE})`, `COUNT({TRUE;1})`, `AVERAGE({TRUE;1})` | 1, 2, 2, 1: a logical value in an array is a number (§4.4) | as measured |
| `ROWS({1;2\|3;4\|5;6})`, `COLUMNS({1;2;3})`, `INDEX({1;2\|3;4};2;1)`, `SUM(INDEX({1;2\|3;4};0;2))` | 3, 3, 3, 6 | as measured |
| `VLOOKUP(3;{1;"a"\|3;"c"};2;0)`, `HLOOKUP(2;{1;2\|3;4};2;0)`, `MATCH(3;{1;2;3};0)`, `LOOKUP(2;{1;2;3};{"a";"b";"c"})` | `c`, 4, 3, `b` | as measured |
| `INDEX({1;2;3};2)`, `INDEX([.A10:.E10];3)`, `INDEX([.A10:.E10];3;)` | 2, the third cell, `#REF!` | as measured (2026-12-22): the one index into a single row is its column, which §6.14.6 calls past the end and every spreadsheet's `INDEX(headers;MATCH(…))` relies on. With an empty column written, `#REF!`, for an array too, where the oracle answers 3 |
| `SUMIF({1;2;3};">1")`, `COUNTIF({1;2;3};">1")` | 5, 2 | `#VALUE!`: §6.16.62 and §6.13.9 test a Reference, which an array is not |
| `[.A1:.A4]*{1\|2\|3\|4}` over three columns and four rows | 1, 4, 9, 16 in each column | as measured |
| `{1;2\|3;4}` over three by four | the array, `#N/A` beyond it | as measured |
| `COUNTIF([.A1:.A4];{">1";">3"})` over three by four | 3, 1, `#N/A` in every row | as measured |
| `{1;2}*{1\|2}`; `{1;2;3}*{1;2}` | 1 2 / 2 4; 1, 4, `#N/A` — a row of two against a row of three is `#N/A` past the shorter | as measured |

Excel writes `{1,2;3,4}`: `,` between columns and `;` between rows, so both separators change
at once, and a logical value bare (`{TRUE,FALSE}`). The import carries numbers, strings and
logical values and refuses any other element (`doc/xlsx-import.md`'s translation table).

### 4.6 The functions that return an array — `MEASURED` (2026-12-05, LibreOffice 26.8)

§6.5's `MMULT`, `TRANSPOSE`, `MINVERSE` and `MUNIT`, and §6.18.29's `FREQUENCY`, return an array:
the whole of it where an array is taken (`SUM(…)`, `INDEX(…)`, `ROWS(…)`, an array formula's
span), its top-left element where one value is. `MDETERM` returns a number. Measured with A1:B2
= 1 2 / 3 4, C1:C2 = 5, 6, D1:D2 = 1, `x`, E1:E6 = 1 2 2 3 5 8, the bins F1:F2 = 2, 5 and G1:G2 =
5, 2, and H1:I2 = 1 2 / 2 4:

| Formula | LibreOffice | This build |
|---|---|---|
| `MDETERM([.A1:.B2])`, `MDETERM({1;2;3\|4;5;6\|7;8;10})`, `MDETERM([.H1:.I2])`, `MDETERM(5)` | −2, −3.000000000000001, 0, 5 — elimination's rounding, and a singular matrix's 0 exactly | as measured: LU with partial pivoting, a pivot of exactly 0 singular |
| `MDETERM([.A1:.A2])`, `MMULT([.A1:.B2];[.C1:.C1])`, `MINVERSE([.A1:.A2])` | `Err:502`: not square, `COLUMNS(A) ≠ ROWS(B)` | `#VALUE!`, the shape refusal |
| `MINVERSE([.H1:.I2])`, `MINVERSE({1;2;3\|4;5;6\|7;8;9})` | `Err:502`; `MINVERSE({1E-20;0\|0;1E-20})` is 1E+20 | `#NUM!`, Excel's answer to "should return an Error value"; only an exact zero pivot is singular |
| an empty cell, text, a number as text or `"3"` in a matrix function's argument | `#VALUE!`; a formula's TRUE is 1 | as measured |
| `MMULT([.A1:.B2];[.C1:.C2])` over two rows; `SUM(…)`; in a plain cell | 17, 39; 56; 17 | as measured |
| `MMULT({1;2};{3\|4})`, `SUM(MMULT({1\|2};{3;4}))` | 11, 21 | as measured |
| `ROWS(MUNIT(2.7))`, `MUNIT("2")` in a plain cell, `MUNIT(0)`, `MUNIT(-1)` | 2, 1, `Err:502`, `Err:502` — an Integer truncates and converts text | 2, 1, `#VALUE!` (Excel's), `#VALUE!` |
| `MUNIT(2)` over three by three | the unit matrix, `#N/A` beyond | as measured |
| `TRANSPOSE([.C1:.C2])`: `ROWS`, `COLUMNS` | 1, 2 | as measured |
| `TRANSPOSE([.D1:.D3])` with D3 empty, over three by three | 1, `x` and nothing in each row; `INDEX(…;1;3)` shows nothing and `ISBLANK` of it is FALSE | an empty element: shown as 0, as any formula that comes to an empty value is, and `ISBLANK` TRUE |
| `COUNTBLANK(TRANSPOSE([.D1:.D3]))` | 1 | `#VALUE!`: §6.13.8 counts a Reference's cells |
| `FREQUENCY([.E1:.E6];[.F1:.F2])` over four rows | 3, 2, 1, `#N/A`: a value counts in the smallest bin at or above it, the last place everything above | as measured |
| the bins 5, 2; the bins 2, 2 over 1 2 2 3 | 2, 3, 1 — counted in order, answered in the bins' own; 3, 0, 1 — the first of equal bins | as measured |
| `FREQUENCY([.E1:.E6];[.J1:.J2])` with no bins; `FREQUENCY([.J1:.J2];…)` with no data | `#VALUE!`; `#VALUE!` | the spec: one count of every value; every count 0 |
| `FREQUENCY` with the bins a two by two range, a row `{2;5}`, or `3` | five places, three, two — the bins read row by row | as measured; §6.18.29's "Bins shall be a column vector" is not enforced, as the oracle does not |
| text in either argument; an error | skipped; `Err:539` | skipped; the error |

### 4.7 Reference lists, `~` — `MEASURED` (2026-12-05, LibreOffice 26.8)

§6.4.13's `~` makes a reference list (§4.9): its left references, then its right ones, a cell two
of them share counted in each. A list goes "where passing one reference results in an identical
computation as an arbitrary sequence of references" (§4.9). Measured through UNO's `setFormula`
and a flat save, with A1:A4 = 1, 2, 3, `x`, B1:B6 = 10–60, C1:C3 = 5, 6, 7, `T.A1:A2` = 100, 200 and
`Jan`, `Feb`, `Mar` with 1, 10, 100 in A1; the stored form is `[.A1:.A3]~[.B1:.B2]`, no
parentheses added:

| Formula | LibreOffice | The spec | This build |
|---|---|---|---|
| `SUM([.A1:.A3]~[.B1:.B2])`, `SUM([.A1:.A3]~[.A2:.A3])`, `SUM([.A1:.B2]~[.A1:.B2])` | 36, 11, 66 — shared cells twice | §6.4.13: "duplicate references to cells are not removed" | as measured |
| `COUNT`, `COUNTA`, `COUNTBLANK`, `AVERAGE`, `MAX`, `MIN`, `PRODUCT`, `SUMSQ`, `STDEV`, `MEDIAN`, `LARGE`, `SUBTOTAL`, `AGGREGATE`, `AND` over a list | each reference in order, as one sequence | §6.3.8 NumberSequenceList | as measured |
| `SUM([.A1]~[$Jan.A1:$Mar.A1])`, `SUM([.A1]~[$T.A1:.A2])` | 112, 301 | §4.9 | as measured |
| `COUNTIF([.A1:.A3]~[.B1:.B2];">1")`, `SUMIF(…)`, `AVERAGEIF(…)` | 4, 35, 8.75 | §6.13.9, §6.16.62: `ReferenceList R` | as measured |
| `SUMIF` over a list with a summed range; `COUNTIF` over a list holding a cuboid; `COUNTIFS` over one | `Err:504`, `Err:504`, `Err:502` | silent; §6.13.10 takes a Reference | `#VALUE!` |
| `AREAS([.A1]~[.B1:.B2])`, `AREAS([.A1]~[.B1]~[.A1])`, `AREAS([$Jan.A1:$Mar.A1])`, `AREAS([.A1])`, `AREAS(1)` | 2, 3, 1, 1, `Err:504` | §6.13.2 | 2, 3, 1, 1, `#VALUE!` |
| `INDEX([.A1:.A3]~[.B1:.B2];2;1;2)`, omitted `AreaNumber`, `SUM(INDEX(…;0;1;2))` | 20, 2, 30 | §6.14.6 | as measured |
| `INDEX(…;1;1;3)` past the list; `INDEX(…;1;1;0)`; an area that is a cuboid | `#REF!`; `Err:502`; `#REF!` | `1 ≤ AreaNumber ≤` the references | `#REF!`; `#VALUE!`; `#REF!` |
| `ISREF([.A1]~[.B1])` | TRUE | §6.13.24: TRUE for a ReferenceList | as measured |
| `ISERROR([.A1]~[.B1])` | FALSE | `Scalar X`, and a list converts to no scalar | TRUE: the conversion's #VALUE! is an error |
| `=[.A1]~[.B1]`, `([.A1]~[.B1])+1`, `N(…)`, `ROWS`, `COLUMNS`, `ROW`, `SHEET`, `SHEETS`, `VLOOKUP`, `MATCH` over a list | `#VALUE!` or `Err:504` | a ReferenceList only where a sequence is | `#VALUE!` |
| `SUMPRODUCT([.A1:.A3]~[.B1:.B3])` | 140, each reference an array multiplied with the next | `ForceArray Array`: a list is none | `#VALUE!` |
| `SUM([.A1:.A3]~1)`, `SUM([.A1]~1/0)` | `Err:502` | "If Left or Right are not of type Reference or ReferenceList, an Error shall be returned" | `#VALUE!`; the operand's own error, `#DIV/0!` |
| `SUM(([.A1]~[.B1]):[.C3])`, `SUM([.A1]:([.B1]~[.C1]))` | the whole of A1:C3, of A1:C1 — one area | §6.4.11: "computed and extended for each element of the list(s)" | as measured |
| `([.A1:.A3]~[.B1:.B3])![.A2:.C2]`, `(…)!([.A2:.C2]~[.A3:.C3])` | two areas, A2 and B2; four | §6.4.12: each combination, those with nothing in common omitted | as measured |
| `([.A1:.A3]~[.C1:.C3])![.B1:.B3]`; `(…)![.A1:.B3]` | `#NULL!`; one area, A1:A3 | §6.4.12: an Error when none is left | as measured |

---

### 4.8 A word spelled like a cell past the sheet's end — `MEASURED` (2026-12-22, LibreOffice 26.8)

Documents defining `RATE2026`, `XFE1`, `date1` and `A1048577` as names for `$Sheet1.$A$1` (19), each
read by a formula `of:=…*2`: 38 every time. Typed in LibreOffice's own notation with no such name,
`=RATE2026*2`, `=XFE1` and `=A1048577` are stored as names (`of:=rate2026*2`) and are errors;
`=XFD1` is stored as `of:=[.XFD1]`. So letters and digits are a cell only up to column XFD and row
1048576, and a name past either.

### 4.9 Numbers a rounding error apart — `MEASURED` (2026-12-30, LibreOffice 26.8)

`0.1+0.2` is stored a little above 0.3. Part 4 §6.4.7 says when two numbers are equal and nothing about how near is
near enough. Measured with pairs *k* units in the last place apart (`1+22*2^(-52)=1`), at 0.3, 1, 1.5, 1.99, 3, 1000.1,
1024 and 1000+1/3, and with whole numbers up to 1E20:

- Two numbers are **equal** when they differ by less than 2⁻⁴⁸ of the smaller one, or by less than half a unit of its
  fifteenth digit (5E-15 for a number from 1 to 10). It is the difference that counts and not what the two round to:
  1.0000000000000149 and 1.0000000000000051 are not equal.
- **Whole numbers** below 2⁵³ are compared exactly. From there on, 9007199254740992 equals 9007199254740991.
- Nothing but 0 equals 0: `1E-20=0` is FALSE.
- `<>`, `<`, `<=`, `>` and `>=` agree with `=`: `0.1+0.2>0.3` is FALSE.
- **`+` and `-` give 0** when their two numbers, one of them negated, are equal in this sense: `0.1+0.2-0.3` is 0, and
  `1000000.1-1000000-0.1` stays -2.33E-11.
- The same comparison is behind `COUNTIF`, `COUNTIFS`, `SUMIF` and their like, `MATCH`, `VLOOKUP` and `LOOKUP` sorted or
  not, `XLOOKUP`, `XMATCH`, `SWITCH` and `MOD` (§4.1). `RANK` compares exactly, and `SUM`, `MAX` and `SUMPRODUCT` do
  not tidy their own results.

This build does as measured, with one function for all of it (`value::nearly`). Two answers differ: an inline array of
numbers is searched as a range is (`MATCH(0.3;{0.1;0.2;0.30000000000000004};0)` is `#N/A` there), and a subtraction in
an array gives 0 as it does in a cell (`SUMPRODUCT([.B3:.B3]-0.3)` is 5.6E-17 there).

## 5. Styles and number formats **[ODS]**

### 5.1 Style elements

`style:style` (family-polymorphic — one element type, `style:family` attribute selects the
allowed property child):

| `style:family` | property child element | governs |
|---|---|---|
| `table` | `style:table-properties` | sheet-wide: `style:width`, `table:display` (sheet visible/hidden), `table:border-model` |
| `table-column` | `style:table-column-properties` | `style:column-width`, `style:use-optimal-column-width` |
| `table-row` | `style:table-row-properties` | `style:row-height`, `style:use-optimal-row-height` |
| `table-cell` | `style:table-cell-properties` (+ optionally `style:paragraph-properties`, `style:text-properties`) | background/border/padding/alignment + font |
| `paragraph` | `style:paragraph-properties`, `style:text-properties` | text-block-level formatting (rarely needed standalone in a cell) |
| `text` | `style:text-properties` | character-run formatting inside `text:p` |

`style:style` attributes: `style:name` (required, referenced via `table:style-name` /
`style:parent-style-name`), `style:parent-style-name` (inheritance — use this instead of
repeating attributes, it's both smaller and matches how LO's own style pool dedups),
`style:data-style-name` (on a `table-cell` style: points to a `number:*-style` for the
display format — this is the link between "how it looks" and "how the number renders"),
`style:master-page-name` (on a `table` style: page-setup/printing; omit for on-screen-only
documents).

**A styled empty cell, and what it costs to keep one** — measured 2026-09-21 over
`sc/qa/unit/data`. An empty `table:table-cell` carrying its **own** `table:style-name` is a
real statement (a bordered blank inside a table, a bold header cell not yet typed into) and
the reader keeps it, under a column repeat and a row repeat each of at most `MAX_TRACK_RUN`:
about 1.1 million addresses over the whole corpus, 86,685 in the worst document. An empty cell
reached only by a column's `table:default-cell-style-name` is **not** kept — that is where the
125.9 billion addresses are, one element repeating a column style across a sheet — and carrying
it needs a per-column side table rather than a style per address. With the change, loop A
reads the corpus in 3.7 s against 2.9 s before. Loop B's evaluation first went from 18 s to
29 s, because an open reference (`A:A`) was bounded by the extent the *writer* uses, which
counts styles, so a bordered blank far below the data stretched every `A:A`. Evaluation now
bounds it by values and formulas alone (`Sheet::cell_extent`), which is the premise the bound
always had, and it is back at 16–18 s with the scoreboard unchanged.

Common `style:table-cell-properties` attributes actually present in the schema:
`style:vertical-align` (`top|middle|bottom|automatic`), `fo:wrap-option` (`wrap|no-wrap`),
`fo:background-color`, `fo:border` / `fo:border-{left,right,top,bottom}` (shorthand:
`"0.05pt solid #000000"`), `fo:padding` / `fo:padding-{left,right,top,bottom}`,
`style:shrink-to-fit`, `style:rotation-angle`, `style:cell-protect`.

**Where text sits down a cell when nothing says** — `MEASURED` (2026-10-06, LibreOffice
26.8, a one-inch row converted to PDF): a cell with no `style:vertical-align`, and one with
`automatic`, put their text's baseline exactly where `bottom` does; `middle` and `top` are the
only values that move it. The default is the bottom of the cell, as it is in every
spreadsheet this format's users have seen, not the middle.

Common `style:text-properties` attributes (observed in real LO fixtures, e.g.
`sc/qa/unit/data/fods/lookup_source.fods`): `fo:font-family`, `fo:font-size`,
`fo:font-weight` (`normal|bold`), `fo:font-style` (`normal|italic`), `fo:color` (`#rrggbb`),
`style:font-name` (references `style:font-face` in `office:font-face-decls` — optional,
`fo:font-family` alone is sufficient and simpler).

Conditional two-branch formatting (e.g. red negative currency) is done at the *number
style* level via `style:map`, not on the cell:
```xml
<number:currency-style style:name="N114">
 <number:text>-</number:text>
 <number:number number:decimal-places="2" number:min-decimal-places="2" number:min-integer-digits="1" number:grouping="true"/>
 <number:text> </number:text>
 <number:currency-symbol number:language="de" number:country="DE">€</number:currency-symbol>
 <style:map style:condition="value()&gt;=0" style:apply-style-name="N114P0"/>
</number:currency-style>
```
(`N114P0` is a second, simpler `number:currency-style` used for the non-negative case —
verified pattern from `sc/qa/unit/data/fods/lookup_source.fods`.)

The **red** of a red negative is the style's own: `<style:text-properties fo:color="#ff0000"/>`
as the first child of the `number:*-style` it colours — the negative style above, not its
`N114P0` branch (LibreOffice's own default currency styles, and every `[Red]` code it converts,
`doc/xlsx-format.md` §3.7). It is drawn over the cell's own text colour; `numfmt::Format::color`
carries it, and the viewport hands a shell the colour of whichever branch the value took.

Full formatting/conditional-formatting extensions beyond this (icon sets, data bars,
color scales) are LO/ODF-1.2-`calcext` territory — see §6 pointers if you need them; treat
as a later increment, not part of the minimal baseline.

### 5.2 Number formats

Root elements (all children of `office:styles` or `office:automatic-styles`):
`number:number-style`, `number:currency-style`, `number:percentage-style`,
`number:date-style`, `number:time-style`, `number:boolean-style`, `number:text-style`. Each
has `style:name` and is built from an ordered sequence of literal/format pieces:

- `number:number` — `number:decimal-places`, `number:min-decimal-places`,
  `number:min-integer-digits`, `number:grouping` (thousands separator, boolean),
  `number:display-factor` (rng:7406, a double the value is divided by before it is shown:
  `1000` shows 26232074.6 as `26,232` under grouping — read only when a whole number above
  one, LibreOffice keeping it through loop C's `formats` case).
  **`number:embedded-text`** (rng:7242) — `MEASURED` (2026-10-06, LibreOffice 26.8): text
  set among a `number:number`'s own digits, the way a telephone or ID format reads. Its
  `number:position` counts **whole digits to the text's right**: `0` puts it just before the
  decimal separator, `3` before the last three digits (`1234567C890`), and a position past the
  number's first digit puts it in front (`F1234567890`); text at a position above 0 drops
  the number's grouping (`1234567G890` under `number:grouping="true"`, `X1234567` in front),
  and text at 0 keeps it (`1,234,567X`, measured 2026-10-27) — how Excel's `#,##0_)` arrives
  in its `.ods`, a space at position 0. A **negative** position
  reaches into the decimals — LibreOffice's extension, the schema's type being a plain integer
  — with `-p` after `p - 1` of them: `-2` shows 1.2345 as `1.2E345`, and LibreOffice's own
  conversion of `#,##0.000" "###" "###` is decimal-places 9, min 3, texts at `-4` and `-7`,
  showing 6,543,210.12345678 as `6,543,210.123 456 78`.
  **A number is drawn from its fifteen digits** — `MEASURED` (2026-12-22, LibreOffice 26.8.3.1,
  `sheet/tests/data/answers/words.txt`): 1.005 under two decimals is `1.01`, though the double is
  a little less, and 1/3 under eighteen is `0.333333333333333000`. Halves round away from zero in
  decimal. A whole number below 2^53 is exact (`1234567890123456`); 2^53 itself is
  `9007199254740990`.
  **A number with no format narrows to fit its column** — `MEASURED` (2026-10-06, LibreOffice
  26.8, columns of 0.55 and 0.9 inches converted to PDF): `154.719066107646` shows as `154.719`
  in the narrow one and `154.7190661` in the wide one, rounded to as many decimals as fit;
  `123456789012` as `1E+11` and `1.23457E+11`, scientific once the whole part does not fit;
  `0.000123456` as `0.00012`. The same values under a format stating four decimals show `###`
  where they do not fit: only the General format narrows.
  **A number is never wrapped** — `MEASURED` 2026-10-27 (LibreOffice 26.8.1.1, PDF export):
  176702 under `#,##0` and 123456.789 with no format, each in a 0.35in column whose cell says
  `fo:wrap-option="wrap"`, both show `###`, as they would without the wrap.
  **A `number:number` with no `number:decimal-places`, alone in its style, is General** —
  `MEASURED` 2026-10-27 (LibreOffice 26.8.1.1, PDF export): under
  `<number:number number:min-integer-digits="1"/>` 2019, 1234.5678 and 0.125 show as `2019`,
  `1234.5678` and `0.125`, and with `number:grouping="true"` beside it 1234567.5 still shows as
  `1234567.5`. Excel writes its `.ods` General this way (`N0`, on every cell). The reader takes it
  as no format.
  **An absent `number:min-decimal-places` is `number:decimal-places`**, not zero —
  `MEASURED` (2026-10-06, LibreOffice 26.8): `decimal-places="2"` alone shows `1` as `1.00`,
  and only `min-decimal-places="0"` beside it shows `1`. The attribute is ODF 1.3's
  (OFFICE-3860), so every ODF 1.2 file states decimals without it and means them all.
  **`number:min-integer-digits="0"` draws no zero before the point** — `MEASURED` 2026-12-22
  (LibreOffice 26.8.3.1, a hand-made `.fods` converted to CSV as shown): 0.75 is `.75` under two
  decimals and 0 is `.00`, and under no decimals 0 is an empty text, `%` with a percent sign
  after it. This is Excel's `#`, which blanks zeros (`#,###`).
  **Digits this model cannot say are no format** — a `number:scientific-number` outside the shape
  below. LibreOffice draws them; here the cell shows its number as it is, since the text around
  the digits alone would hide the value.
- **`number:fraction`** (rng:7275) — a number as a whole and a fraction. `MEASURED` 2026-12-23
  (LibreOffice 26.8.3.1): Excel's `# ?/?` converts to `number:min-integer-digits="0"
  number:min-numerator-digits="1" number:min-denominator-digits="1"
  number:max-denominator-value="9"`, `# ??/??` to 2, 2 and 99, `# ??/16` to
  `number:denominator-value="16"` and no denominator digits. What it shows:
  - **The nearest fraction** with a denominator up to the largest, the smallest denominator
    among equals: 3.14159265 is `3 1/7` up to 9, `3 14/99` up to 99 and `3 16/113` up to 999.
    **A fixed denominator** is never reduced, `4/8`, and a half goes down: 12.0625 in eighths is
    12, 0.75 in halves `1/2`.
  - **Blanks keep a column of them lined up**, each a figure space (U+2007), as wide as a digit:
    the numerator is padded in front to min-numerator-digits and the denominator behind to
    min-denominator-digits (` ␣1/2␣`, `3 14/99`), and a whole number is followed by all of
    them, `3 ␣ ␣` — for a fixed denominator the numerator's alone. A whole part of 0 is not drawn
    under min-integer-digits 0, but the space after it is; 0 itself is `0 ␣ ␣`. `TEXT`
    answers with the same blanks.
  - **min-numerator-digits 0** (Excel's `# #/#`) keeps no blanks: `1/2`, `3 3/4`, `3`. LibreOffice
    writes it back as 1.
  - **Without number:min-integer-digits the fraction is improper**: `7/2`, `-15/4`, `0/1`, `1/1`.
  - `number:grouping="true"` groups the whole part. A negative number has a leading `-`, before
    the space (`- 1/2`), and one that rounds to nothing has none.
  - A fraction with no min-numerator-digits is drawn as General.
  - *Departures.* LibreOffice reads `max-denominator-value="5"` as 9; this build searches up to
    5, as the attribute says. Its `loext:zeros-numerator-digits`, from Excel's `0/0`, is no ODF
    and not kept, so a whole number under `0 0/0` shows blanks rather than `0/1`.
- **`number:scientific-number`** (rng:7470) — a mantissa and a power of ten. Besides
  `number:decimal-places`, `number:min-decimal-places` and `number:min-integer-digits` it takes
  `number:min-exponent-digits`, `number:exponent-interval` and `number:forced-exponent-sign`
  (rng:7477). `MEASURED` 2026-12-04 (LibreOffice 26.2, a hand-written `.fods` converted to CSV
  as shown): LibreOffice converts Excel's `0.00E+00` to decimal-places 2, min-decimal-places 2,
  min-integer-digits 1, min-exponent-digits 2, exponent-interval 1, forced-exponent-sign true,
  and `##0.0E+0` to the same with 1, 1, 1, 1 and an **interval of 3**. What it shows:
  - **The exponent is a multiple of the interval**, the mantissa's whole part between one and
    `interval` digits: under interval 3, 1.23e-5 is `12.3E-6`, 0.5 is `500.0E-3` and 123456789
    is `123.5E+6`. **An absent interval is the minimum integer digits**: min-integer-digits 2
    with no interval shows 12345.678 as `01.2E+4` and 1234.5 as `12.3E+2`, the exponent even.
  - **The whole part is padded with zeros to min-integer-digits**: min 3 and interval 3 show
    1.23e-5 as `012.30E-06`, and 0 as `000.00E+00`.
  - **Rounding carries into the exponent**: 9.999 under two decimals is `1.00E+01`, and under
    interval 3 with one decimal `10.0E+0`.
  - **The exponent has at least min-exponent-digits**, more when it needs them: `1.23E-005`
    under 3, `1.00E+100` under 2. **`number:forced-exponent-sign="false"` drops the plus only**:
    `1.23E04`, `1.23E-05`. Absent, the plus shows.
  - Decimals behave as `number:number`'s: an absent min-decimal-places is decimal-places
    (`1.00E+00`), and below it trailing zeros go (decimal-places 3, min 1: `1.235E+04`,
    `1.0E+00`, `9.999E+00`). A negative value has a leading `-`; zero is `0.00E+00`.
  - **The decimal separator is the style's locale's**: `number:language="de"
    number:country="DE"` shows `1,23E+04`. The `E` is the same in every locale.
  - min-integer-digits 0 is drawn inconsistently — 1.23e-5 under two decimals as `1.20E-04`
    — so this build draws it as 1, and loop C compares the attribute rather than the text.
- `number:text` — literal text/separator between pieces (also used as a leading `-` for
  negative-value sub-styles).
- `number:currency-symbol` — element content is the symbol, `number:language` /
  `number:country` pick the locale form.
- `number:day`, `number:month`, `number:year`, `number:day-of-week`, `number:era` —
  each takes `number:style="short|long"`; assemble with `number:text` literals between
  them, e.g. ISO date: `year(long) + "-" + month(long) + "-" + day(long)`.
- `number:hours`, `number:minutes`, `number:seconds` — analogous, for `number:time-style`.
  **`number:truncate-on-overflow="false"`** on the *style* (rng:7591; time styles only) makes it
  count a length of time rather than read a clock — Excel's `[h]:mm`. `MEASURED` 2026-12-23
  (LibreOffice 26.8.3.1):
  - **The first unit takes the whole time**, whichever it is: 1.5625 is `37:30`, `2250:00` under
    minutes and seconds, `135000` under seconds. The units after it wrap as usual.
  - **The time is rounded to the decimals its seconds show**, to a second where it shows none,
    and only then cut: 2.9999999 days is `72:00` under hours and minutes and `71:59:59.99` under
    two decimals. (A clock's `h:mm` is cut from the same rounded seconds.)
  - **A length below zero has a `-`** in front of everything, literal text included, unless it
    rounds to nothing: `-6:00`, `-T 37h`; -8.64 seconds is `-0:00`. A `value()<0` branch supplies
    none, as with a number.
  - With `number:am-pm` the hours past twelve lose twelve, once: `25:30 PM`.
  - A **date** style cannot count: `yyyy-mm-dd [h]:mm` converts to literal brackets. Nor can a
    unit after the first (`h:[mm]`), whose bracket LibreOffice drops.
  - A time cell with no style of its own is written with one that counts when its value is below
    zero or a day and more: LibreOffice shows `PT33H45M00S` under a clock as `09:45:00`.
- `number:fill-character` (rng:7253) repeats its text to the width of the column, and
  LibreOffice writes Excel's `*x` as one; `_x`, a blank as wide as a character, has only its
  `loext:blank-width-char`. Neither is read (`doc/not-doing.md` §3).
- `number:boolean` — for `number:boolean-style` (renders as locale True/False text).

A `table-cell` style references its number format via `style:data-style-name="N2"`
(pointing at a `number:*-style style:name="N2"`) — the cell's `office:value-type` +
`office:value` is the *actual* numeric value; the number style only controls *display*.
Keep these consistent (a `percentage` value-typed cell should point at a
`number:percentage-style`, etc.) even though the schema doesn't cross-check it — LO will
still render inconsistent pairings, just confusingly.

**Three rendering rules nothing in the spec states, measured against LibreOffice** on
2026-09-20 by converting `xlsx/tests/data/corpus/numfmt/*.xlsx` to `.fods`, then converting the
oracle's own output to CSV and reading the text it renders for every cell. Excel's four-section
number formats are what made all three reachable (`doc/xlsx-format.md` §3.4), and all three were
wrong here before:

1. **A style carrying a `style:map` supplies no minus sign of its own.** It is the fallback its
   own branches left over, and it spells whatever sign it wants — `#,##0.00;[Red](#,##0.00)`
   converts to a *bracketed* style with a `value()>=0` map onto the plain one, and renders
   −1234.5 as `(1,234.50)`. This rule was already in the code.
2. **A branch reached through a `value()<0` or `value()<=0` map supplies none either** — the
   condition has already said the value is negative, so a minus would say it twice. A branch
   reached through any *other* condition keeps its sign: `[<50][Red]0;[>500][Blue]0;[Green]0`
   renders −50 as `-50`, because `value()<50` says nothing about zero. The bug this fixed was
   `-(1,234.50)` for a three-section format, whose negative branch is reached by a map rather
   than being the style itself.
   **A format that draws no digits has no minus either** — `MEASURED` 2026-12-22 (LibreOffice
   26.8.3.1): −5 under `text` alone, or in a branch that says `low` for `value()<5`, shows
   `text` and `low`; a branch `low `+digits shows `-low 5`.
3. **`number:text-content` renders a number's own spelling**, not nothing: a cell holding
   1234.5678 under a `number:text-style` shows `1234.5678`. §16.27.28 is "the text of the cell",
   and a number has one. The bug this fixed was an empty cell for every number formatted `@`.

**The document's own font size** is `fo:font-size` on the same default cell style's
`style:text-properties` (rng:13403), the size every cell that names none is set in. LibreOffice
writes `10pt` there in every document, and a document with no default style is 10pt in it too
(`grind_sheet::look::DEFAULT_FONT_PT`). Measured 2026-10-26 (LibreOffice 26.8.1.1, PDF export,
`pdftotext -bbox`): with `fo:font-size="14pt"` on the default style, an unstyled cell's words are
15.6pt tall — set in 14pt. **The named `Default` cell style outranks it**: with no default style
and `fo:font-size="20pt"` on `style:style style:name="Default"`, an unstyled cell's words are
22.3pt tall. Excel writes its `.ods` that way (11pt Calibri on `Default`, no default style), so
the reader takes `Default`'s size, where it states one, as the document's. `Document::default_font_size` holds it when it is not 10pt, and the
writer puts it back on the default style; a viewport resolves it onto each cell that names no
size, so a shell drawing relative to 10pt draws it right. An `.xlsx`'s default font (the first
`<font>`, Calibri 11 in every Excel workbook) arrives there.

**The document's own language — where it lives, and what it does not do.** A document states
its default language on the default *cell* style: `office:styles` →
`style:default-style style:family="table-cell"` → `style:text-properties` with `fo:language` and
`fo:country` (`style-default-style` at rng:10412, the text properties' `fo:language` and
`fo:country` at rng:13540 and rng:13555). Measured from
`sheet/tests/data/kb/minimal-libreoffice.fods`, which a German LibreOffice wrote:
`fo:language="de" fo:country="DE"` there, beside the Asian and complex-script languages (which
this build neither reads nor writes), and **no `number:language` on the plain number styles
beside it** — only the `number:currency-symbol` of its euro format carries one. A document
LibreOffice writes relies on something other than the format for the separators of every plain
number.

What that something is was measured next (LibreOffice 26.8.0.3, running in `en-US`, by eye in its
own window): a hand-written, schema-valid document whose default cell style says `de-DE`, holding
1234.5 once with no format and once under an unmarked `#,##0.00`, renders **`1234.5` and
`1,234.50`** — exactly what the same document says with `en-US` there instead. **LibreOffice does
not render numbers by the document's language; it renders them by the locale of the machine
that opened it.** The same German file shows `1.234,50` on a German desktop and `1,234.50` on
this one.

So this build takes the document's language as *its* rule and makes the file say it too:

- **Reading**: `Document::locale` is `fo:language`/`fo:country` off that default style — the
  document's own statement, rather than whoever happens to be looking at it.
- **Rendering**: a format with no locale of its own, and a number with no format at all, show
  the document's separators. That is the portable reading of a document LibreOffice renders
  machine by machine: the answer does not change with the desktop.
- **Writing**: the default style carries the locale when the document has one, and nothing when
  it does not (R3) — in the flat file's own `office:styles`, and in a package's `styles.xml`,
  since `content.xml`'s root has no room for `office:styles`. Measured (loop C's `german` case):
  a German document written this way comes back from `soffice --convert-to` still German, in
  both forms. A document that states **no** locale comes back stating LibreOffice's own — the
  converting machine's `en-US` here — which is the oracle filling in a default rather than the
  document losing anything, and why loop C compares a locale only where the document states
  one. **Every format this build creates carries its locale explicitly**
  (`number:language`/`number:country` on the style, which LibreOffice *does* honour — measured in
  the same window: the same `#,##0.00` marked `de-DE` renders `1.234,50` there), so a format made
  in a German document renders `1.234,50` in LibreOffice on any machine. A General cell cannot carry one — there is no style to put it on
  — and shows whatever the opening LibreOffice's own locale says, which is LibreOffice's
  behaviour for every document and not something a file can change.
- **Typing**: the document's decimal point and grouping are what a typed number is read with
  first (`1,5` is one and a half in a German document) — this build's rule, not LibreOffice's,
  which reads input by the machine's locale too. Since 2026-10-17 what the document's spelling
  cannot mean is read the **other** way (`1.5` and `1,234.5` in German are numbers, not text), and
  the one ambiguous shape — one separator, then exactly three digits (`1.234`) — is read the
  document's way; both come back with a sentence every client shows after the entry, and `'`
  still keeps anything as text. `sheet/src/reading.rs` is the rule and its reasons. A CSV field
  is read strictly, since `csv::input` has already spelled it the ISO way.

**A negative number shown as zero has no minus** — `MEASURED` 2026-12-06 (LibreOffice
26.8.3.1, a hand-made `.fods` converted to CSV "as shown"): −0.3 under `0` shows `0`, −0.04 under
`0.0` shows `0.0`, −0.279 under `0"pp"` (an embedded text, DfT's `env0502.ods`) shows `0pp`, −0.3%
under `0%` shows `0%`, and −0.6 under `0` shows `-1`. The sign follows the digits shown, not the
value. A `style:map` on `value()<0` still picks its branch by the value: −0.3 under a bracketed
negative branch shows `(0)`.

### 5.3 Style pooling (minimality + correctness)

Define each distinct formatting/number-format combination exactly once as a named
automatic style, then reference it by name from every cell/row/column that needs it.
Do not inline per-cell property sets (there is no such construct — all formatting is via
`table:style-name` indirection) and do not emit duplicate `style:style` elements for
identical property sets. This mirrors LO's own internal item-pool/flyweight design (see
architecture doc) and is the single biggest lever for keeping large sheets small.

### 5.4 What LibreOffice does *not* give back as written

Measured, not read: a document carrying each property below was converted with

```sh
soffice --headless --convert-to fods in.fods
```

and the output compared with the input. Everything not listed here came back byte-identical,
including `fo:background-color`, `fo:color`, `fo:font-size`, `fo:font-weight`,
`fo:font-style`, `fo:text-align`, `style:vertical-align` and `fo:wrap-option`.

| Written | Comes back as | Why it matters |
|---|---|---|
| `fo:border="0.5pt solid #000000"` | `0.51pt solid #000000` | Widths go through LO's internal integer unit and back, so a round trip is **not** exact. `1pt` → `0.99pt`, `0.05pt` → `0.06pt`. Compare widths numerically, never as text. |
| `fo:font-family="Liberation Sans"` | `style:font-name="Liberation Sans1"` | The family is replaced by a reference into `office:font-face-decls`, a second vocabulary. A reader that only knows `fo:font-family` loses the font. |
| edges left unset | `fo:border-bottom="none"` etc. | LO writes every edge explicitly. `"none"` is the *absence* of a border, so a model that stores it as a value makes two equal styles unequal. |
| `fo:margin-left="0.5cm"` (an indent) | `0.1965in` (2026-10-05, LibreOffice 26.8 on a US-locale machine) | A length comes back in the converting machine's unit, rounded. Compare as a length. |
| — | `fo:margin-left="0cm"`, `style:rotation-angle="0"`, `style:text-underline-style="none"`, `style:text-line-through-style="none"` on every cell style | Each is the absence of the property, which the reader reads as no value — as it reads `"none"` borders. |
| — | `style:text-align-source`, `style:repeat-content` | Added unasked. Harmless, and a reminder that a style comes back with more than it left with. |

An **autofilter** keeping a set of values in one column, written as a `table:filter-condition`
(`table:operator="="`, one `table:filter-set-item` per value) directly under `table:filter`,
comes back wrapped in a `table:filter-or` of that one condition (2026-10-18, LibreOffice
26.8.1.1, `sheet/tests/data/functions/math.fods`). An `or` of one condition is that
condition, and an `or` whose conditions all name one column is the union of their values;
only an `or` across columns says something a set of values per column cannot.

A style applied to every cell of a column also comes back on the **column**
(`table:table-column table:default-cell-style-name=…`) with the cells themselves unstyled,
which is why cell-style resolution has to consult the column default (§5.1) rather than the
cell alone.

**`style:use-optimal-row-height="true"` is re-measured on loading** — `MEASURED` 2026-10-26
(LibreOffice 26.8.1.1, its own corpus converted to `.fods`): `autoheight2rows.ods` stores
0.2083in on rows holding five wrapped lines and comes back at 0.798in; across 304 of its own
documents a row so marked comes back at whatever its content needs, taller or shorter than
stored. A row without the flag keeps its height. The stored height is a measurement the content
may outgrow (`Sheet::row_measured`); a column's `style:use-optimal-column-width` is not
re-measured. Since the oracle re-measures such a row in its own face, a grid re-measures it in
its own: never shorter than the grid's row for one line of its face
(`grind_sheet::autoheight::heights`). LibreOffice's one line of 10 pt Liberation Sans is
0.452 cm, which left a larger grid face crowding the row's top.

**A merge grows its row when it spans only one** — `MEASURED` 2026-10-26 (LibreOffice 26.8.1.1,
an `.xlsx` with 22pt bold text in `A1`, converted to `.fods`): merged over `A1:C1`, unmerged, and
with or without Excel's stored `ht`, row 1 comes back at the same optimal 0.4555in; merged over
`A1:C2`, rows 1 and 2 both stay at the default 0.2083in. A one-row merge is measured like a
cell as wide as its columns; a taller one grows nothing.

**A line break grows its row, wrapping or not** — `MEASURED` the same day: cells reading `x`
LF `y` and `lf` LF `lf`, unstyled, in an `.xlsx` the oracle converted, come back on rows of
0.3728in, twice the 0.1917in of their neighbours.

**Turned text grows its row to the turned box** — `MEASURED` the same day: `TextRotation = 45`
in Calibri 11 at 45° (ClosedXML's `StyleAlignment.xlsx`, row 8) comes back 0.9016in, 64.9pt; the
text is 79.4pt wide and its line 13.4pt tall in Carlito, Calibri's metric twin, and
`79.4·sin 45° + 13.4·cos 45°` is 65.6pt.

---

### 5.5 A filter that compares numbers

`MEASURED` 2026-12-27 (LibreOffice 26.8.4.1; filters set through its API and saved as `.fods`, and
hand-made `.fods` files loaded, refreshed and saved).

**What it writes.** One `table:filter-condition` per comparison: `table:operator` is `>`, `>=`, `<`, `<=`,
`=` or `!=`, `table:value` the plain number and `table:data-type="number"`. A date is its serial number.
Several comparisons of one column stand side by side in a `table:filter-and`. A lone `=` or `!=` comes back in a
`table:filter-or` of its own.

**What it reads.** `<>` is `!=`. Without `table:data-type`, or with `text`, an order operator whose value is a
number compares numbers all the same.

**Which rows stay.**

| Condition | A number | Text, an empty cell, an error |
|---|---|---|
| `>` `>=` `<` `<=` | compared; `TRUE` is 1 | hidden, whatever the text spells |
| `=` | compared | hidden, but for text spelling exactly the number (`5000`; not `5,000`, not ` 5000`) |
| `!=` | compared | stays, but for that same text |

**A number is compared as its format shows it**, not as it is stored: 0.124 under `0%` is 0.12, 1.005 shown
as `1.01` is more than 1, 1234567 under `#,##0,` is 1235000, 12345 under `0.00E+00` is 12300. A fraction
(`# ?/?`) is compared as stored, and so are dates and times: 46023.5 is not 46023, though only the day shows.
0.1+0.2 with no format equals 0.3.

**On loading**, the conditions are not applied: which rows show is what the file's `table:visibility` says until
the filter is refreshed. An *or* over one column beside a condition on another column is dropped; alone it is
kept.

## 6. LibreOffice-only extensions **[ODS]**

These are outside the OASIS schema (not in `OpenDocument-v1.4-schema.rng`); only declare
their namespaces if you actually emit one of their attributes/elements. Omitting them never
breaks ODF validity — LO simply falls back to standard behavior/recomputation.

- `loext:spill="true"` on a `table:table-cell` carrying a dynamic-array formula — marks
  that the formula is expected to spill into following (currently-empty) cells; LO
  recomputes spill extent itself, so this is a hint, not load-bearing (observed in
  `sc/qa/unit/data/fods/DynamicArraySpill.fods`).
- `loext:*` attributes also appear on `style:text-properties` (e.g. `loext:opacity`) and in
  the package `META-INF/manifest.xml` for encryption metadata (`loext:keyinfo`) — irrelevant
  unless you're doing encrypted documents or the specific extended text property.
- `calcext:` namespace — pivot table (`office:spreadsheet` DataPilot) definitions and some
  conditional-format extensions beyond plain `style:map`. Out of scope for the minimal
  baseline; if/when needed, the authoritative grammar lives in LO's own
  `sc/source/filter/xml/xmlstyle.cxx` / `xmlexprt.cxx` (export side) and
  `sc/source/filter/xml/xmlimprt.cxx` (import side) — read those for the exact
  element/attribute names before implementing, don't guess.
- Sparklines (`sc/source/ui/sparklines`, in-cell mini-charts) also serialize through a
  LO-specific extension block; same guidance — inspect the exporter before implementing,
  treat as a post-baseline feature.

- `calcext:value-type="error"` on a `table:table-cell` — how LO marks a cell whose formula
  evaluated to an error. Part 4 §4.6 says an error result "shall be stored as if it was a
  string", in `office:string-value`; **LO stores the empty string there and puts the error
  name only in the display `text:p`**:

  ```xml
  <table:table-cell table:formula="of:=NA()" office:value-type="string"
                    office:string-value="" calcext:value-type="error">
   <text:p>#N/A</text:p>
  </table:table-cell>
  ```

  (observed in `sc/qa/unit/data/functions/fods/reference_operators.fods`, and in every
  fixture with a cached error). A reader that trusts `office:string-value` therefore loses
  *which* error it was, and cannot tell a failed formula from one that returned `""`. The
  rule that recovers it: when `calcext:value-type` is `error`, the display text is the
  value. Loop B depends on this — an error fixture is unverifiable without it.

- `loext:data-type` on a `table:filter-condition` — `MEASURED` (2026-10-06, LibreOffice
  26.8, `sc/qa/unit/data/ods/autofilter-colors.ods`): an autofilter **by colour** rather than
  by value. `"background-color"` compares the cell's fill and `"text-color"` its font colour,
  and `table:value` holds a colour (`#e8f2a1`) or a keyword (`transparent`,
  `window-font-color`) rather than anything a cell displays:

  ```xml
  <table:filter-condition loext:data-type="background-color" table:value="#e8f2a1"
                          table:operator="=" table:field-number="0"/>
  ```

  A reader that ignores the attribute reads a condition on values no cell holds, and hides
  every data row — rows the file itself leaves visible. Reading it as a value condition is
  therefore wrong, not merely incomplete.

Practical rule: **use the OASIS-standard element/attribute for anything ODF already covers
(values, formulas, borders, number formats, merges) — reach for `loext`/`calcext` only for
the handful of features ODF genuinely has no vocabulary for.**

---

## 7. Minimal templates

### 7.1 Absolute minimum flat ODS (one empty sheet, one empty cell)

Byte-for-byte pattern confirmed against `sc/qa/unit/data/fods/tdf144758-dbdata-no-orientation.fods`:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
 <office:body>
  <office:spreadsheet>
   <table:table table:name="Sheet1">
    <table:table-column/>
    <table:table-row>
     <table:table-cell/>
    </table:table-row>
   </table:table>
  </office:spreadsheet>
 </office:body>
</office:document>
```

### 7.2 Flat ODS with data, one style, one number format, one formula

```xml
<?xml version="1.0" encoding="UTF-8"?>
<office:document
    xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
    xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
    xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
    xmlns:number="urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0"
    xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
    xmlns:of="urn:oasis:names:tc:opendocument:xmlns:of:1.2"
    xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
    office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
 <office:automatic-styles>
  <number:number-style style:name="N2">
   <number:number number:decimal-places="2" number:min-decimal-places="2" number:min-integer-digits="1"/>
  </number:number-style>
  <style:style style:name="ce1" style:family="table-cell" style:data-style-name="N2">
   <style:table-cell-properties fo:background-color="#ffff00"/>
   <style:text-properties fo:font-weight="bold"/>
  </style:style>
 </office:automatic-styles>
 <office:body>
  <office:spreadsheet>
   <table:table table:name="Sheet1">
    <table:table-column table:number-columns-repeated="2"/>
    <table:table-row>
     <table:table-cell office:value-type="float" office:value="10"/>
     <table:table-cell office:value-type="float" office:value="20"/>
    </table:table-row>
    <table:table-row>
     <table:table-cell table:style-name="ce1" table:formula="of:=SUM([.A1:.B1])" office:value-type="float" office:value="30">
      <text:p>30.00</text:p>
     </table:table-cell>
    </table:table-row>
   </table:table>
  </office:spreadsheet>
 </office:body>
</office:document>
```

### 7.3 Package (.ods) layout for the same content

```
mimetype                    (STORED, first entry, raw bytes, no newline)
META-INF/manifest.xml
content.xml                 (root office:document-content; automatic-styles + body as above)
styles.xml                  (root office:document-styles; empty/minimal is fine — see §1.4)
```
`content.xml` differs from the flat form only in root element and omitting the `office:mimetype`
attribute (that lives only in the manifest for package form):
```xml
<office:document-content xmlns:office="..." xmlns:table="..." ... office:version="1.4">
 <office:automatic-styles> ... </office:automatic-styles>
 <office:body><office:spreadsheet> ... </office:spreadsheet></office:body>
</office:document-content>
```

---

## 8. Reading / import architecture **[GENERIC]**

LO does not parse ODF with a DOM + XPath-style approach. It uses a **streaming SAX "fast
parser"** driving a **stack of per-element context objects**, dispatched by an **integer
token** resolved from `(namespace-URI, local-name)` rather than by string/prefix matching.
This is the architecture to replicate — it is what makes LO's reader naturally tolerant of
noisy documents, almost as a side effect of the design rather than through bolted-on
special-casing. Translating it to Rust:

```rust
trait ElementContext {
    // Return Some(child) to handle a recognized child element; return None to make
    // the framework install a default no-op context that swallows that child's
    // whole subtree (text, attributes, further descendants) silently.
    fn start_child(&mut self, name: ResolvedName, attrs: &Attributes)
        -> Option<Box<dyn ElementContext>> { None }
    fn characters(&mut self, text: &str) {}
    fn end(&mut self, name: ResolvedName) {}
}
```
This mirrors `SvXMLImportContext` exactly: `createFastChildContext` /
`createUnknownChildContext` both default to returning `nullptr`
(`xmloff/source/core/xmlictxt.cxx:54-64`), and when a context's callback returns null,
`SvXMLImport::startFastElement`/`startUnknownElement` (`xmloff/source/core/xmlimp.cxx:1008-1023`,
`:1046-1067`) install a bare `SvXMLImportContext` — whose `characters`, `startFastElement`,
`startUnknownElement` and `endFastElement` are all empty no-ops
(`xmloff/source/core/xmlictxt.cxx:36-52`) — as the handler for that element and everything
under it. **Nothing has to specifically detect "junk"; anything not explicitly recognized
is structurally inert.** Build your reader the same way: one context type per element you
care about, a fallback "ignore" context for everything else, pushed/popped on a stack that
mirrors the XML nesting.

### 8.1 Name resolution: URI first, prefix is irrelevant

Namespace prefixes in the wild vary (`office:`, `ns0:`, no prefix + default xmlns, etc).
LO never compares prefix strings. Every namespace URI is registered once into a stable
integer key (`SvXMLNamespaceMap::Add`, `xmloff/source/core/namespacemap.cxx`); an
unrecognized URI still gets a key (with an `XML_NAMESPACE_UNKNOWN` flag set,
`namespacemap.cxx:93-96`) rather than failing. Element/attribute dispatch then matches on
`(namespace-key, local-name)` pairs against a static token table
(`xmloff/source/core/xmltoken.cxx`, `xmltkmap.cxx`), which is effectively a perfect hash —
O(1), and total: an unmatched pair simply yields "no token", which is the trigger for the
default-ignore behavior in §8 above. **Design your Rust reader's dispatch table the same
way: key on `(uri, local_name)`, never on the prefix string written in the document,** and
make "unrecognized URI" and "unrecognized local name under a recognized URI" both route to
the same harmless ignore-path rather than being distinguished error cases.

Also note namespace declarations are **not global** — they can be introduced or shadowed on
any element, not just the document root (`processNSAttributes` in `xmlimp.cxx:1000`, with
an explicit "rewind map" pushed/popped per element so a child's redeclaration doesn't leak
to its siblings, `PutRewindMap`/`xmlimp.cxx:1026-1027`). Keep a **stack** of namespace
scopes, not one flat map, exactly mirroring the element stack.

### 8.2 Two-tier strictness: normal parse, then a separate repair pass

LO's philosophy is *not* "make every check lenient." A handful of checks are deliberately
strict (see §9's last item). Instead, when something structural fails outright, LO retries
under an explicit, separate relaxed mode rather than quietly downgrading its normal checks
(`RepairPackage` storage property gating `IsODFVersionConsistent`,
`xmloff/source/core/xmlimp.cxx:1899-1908`; `ZipFile`'s constructor takes a `bForceRecovery`
flag that switches `readCEN()` for the byte-scanning `recover()`,
`package/source/zipapi/ZipFile.cxx:93-97`). Model your reader the same way: an initial
strict/fast parse, and a fallback recovery mode that only engages on outright structural
failure (bad zip, unparseable XML), not a single pass with leniency sprinkled everywhere.

---

## 9. Tolerant reading playbook (handling messy real-world documents) **[ODS]**

Concrete behaviors to copy, each independently verified against LO source. None of these
require detecting "is this document messy" up front — they're just how the normal reader
always behaves.

**Unknown elements, attributes, and whole namespaces (foreign vendor extensions, LO
features from a newer version than you support, editor-added metadata, etc.): ignore and
skip, don't fail the document.** This falls out of §8's default-context behavior for free.
Explicitly do *not* attempt to validate against the full RNG schema at load time — treat
the schema as a spec for what you *emit*, not a filter for what you *accept*.

**Never trust a repeat/span count enough to allocate off it directly.** `table:number-rows-repeated`
and `table:number-columns-repeated` are clamped to the sheet's own hard row/column limit
before use:
```
nRepeatedRows = std::max(it.toInt32(), 1);
nRepeatedRows = std::min(nRepeatedRows, pDoc->GetSheetLimits().GetMaxRowCount());
```
(`sc/source/filter/xml/xmlrowi.cxx:76-77`; the column equivalent is
`sc/source/filter/xml/xmlcoli.cxx:59`). A document claiming
`table:number-rows-repeated="4000000000"` must clamp to your own max sheet size (e.g.
1,048,576) before doing anything with the count — otherwise a hostile or simply
buggy/generated file is a trivial memory-exhaustion vector.

**Missing or unparseable value attributes degrade to a safe default, never abort the cell
or the document.** `office:value`/`office:date-value`/`office:time-value` parse into a
double that's pre-seeded with `NaN` (`sc/source/filter/xml/xmlcelli.cxx:122`); if nothing
parses into it, later code checks `std::isfinite(fValue)` and substitutes `0.0`
(`xmlcelli.cxx:1180-1181`) rather than propagating an error. `office:string-value` is
genuinely optional even where present in the grammar — when absent, the imported string
value falls back to the cell's own paragraph text (`GetFirstParagraph()`,
`xmlcelli.cxx:1580`), matching the ODF rule that display text *is* the value when no
explicit value is given. Implement value parsing as "try to extract a typed value; on any
failure, fall back to empty/0/derived-from-text" — never as "malformed attribute ⇒ reject
document."

**Recognize the same semantic attribute under more than one namespace when a real ecosystem
splits on it.** Cell value-type is accepted as both `office:value-type` *and*
`calcext:value-type` (`xmlcelli.cxx:196,200`, same handling code for both tokens) — LO
tolerates an alternate/legacy namespace for a concept without treating it as unknown. When
you encounter a document from a different, non-LO ODF producer that namespaces something
slightly differently than the OASIS-standard attribute, prefer resolving by known meaning
across a small set of accepted `(namespace, local-name)` aliases over rejecting it.

**Dangling/unresolvable references (a `table:style-name` or number-format name that doesn't
exist) are dropped silently, not treated as corruption.** Style application in
`ScXMLImport::SetStyleToRanges` looks the style up and only acts `if (pStyle)` is non-null
(`sc/source/filter/xml/xmlimprt.cxx:984-1005`) — a broken reference just means "no style
applied," full stop. Apply the same rule to every name-based cross-reference you support
(named ranges, data-style links, validation names): resolve-if-present, silently skip if
not, never hard-fail the containing element.

**Malformed or unrecognized formula text is preserved verbatim as an error token, not
rejected.** The formula compiler's tokenizer, on hitting text it cannot parse as a known
function/operator, emits an `ocBad` opcode carrying the original substring untouched
(`sc/source/core/tool/compiler.cxx`, e.g. `:4757`, `:4802`, `:4955`, `:5064`, comment at
`:5010`: *"ocBad to preserve input instead of #REF!"*), and unresolvable names set
`FormulaError::NoName` on that token (`compiler.cxx:4065,5127`) rather than aborting
compilation. The cell ends up showing a formula error (e.g. `#NAME?`), but the sheet
finishes loading and the *original formula text survives* for a later re-save. Implement
formula parsing so a single unparseable token degrades to "store raw text + mark this cell
as formula-error," scoped to that cell only.

**Corrupt or non-standard ZIP structure gets a second, brute-force pass instead of an
immediate failure.** The reader first trusts the End-Of-Central-Directory record
(`ZipFile::readCEN()`); if that fails to parse consistently, it falls back to
`ZipFile::recover()`, which linearly scans the raw file byte-by-byte for local-file-header
(`'P','K',3,4`) and data-descriptor (`'P','K',7,8`) signatures and reconstructs the entry
table from those (`package/source/zipapi/ZipFile.cxx:1827` on, loop at `:1844-1889`),
ignoring the (possibly wrong/truncated) central directory entirely. This handles files with
a missing/corrupt central directory, appended junk, or naive/streaming zip writers that
never finalized one properly. Implement the same two-step read: parse EOCD → central
directory normally; on any inconsistency, fall back to a linear local-header scan of the
whole byte stream rather than surfacing a hard error.

**Whitespace-only text between structural elements (pretty-printing indentation many
tools/humans add) must never be mistaken for cell content.** Only contexts that explicitly
override the text-callback (e.g. inside `text:p`) accumulate characters; every other
context's default is a no-op (`xmlictxt.cxx:66-68`) — so indentation whitespace sitting
between e.g. `</table:table-row>` and the next `<table:table-row>` is automatically
discarded rather than needing a special "skip whitespace" pass.

**The one place LO is deliberately strict, not lenient — don't accidentally loosen it.**
For ODF ≥ 1.2, the document version recorded in `META-INF/manifest.xml`'s root
`manifest:file-entry` and the `office:version` attribute on `content.xml`'s root element
must match exactly; a mismatch throws a hard `SAXException` wrapping a `ZipIOException`
during parsing (`xmloff/source/core/xmlimp.cxx:986-993`, gated by
`IsODFVersionConsistent`, `:1880-1917`), *unless* the storage is explicitly opened in
repair mode. If your reader needs to tolerate this particular mismatch too, do it the way
LO does — as an explicit, opt-in "repair" retry (§8.2) — not by silently ignoring version
metadata everywhere, since version does matter for correctly interpreting some
grammar/behavior differences across ODF revisions.

---

## 10. Forward-looking: other document types **[GENERIC]**

Section 1 (packaging: mimetype/manifest/flat-root rules) is format-agnostic — reuse it
unchanged. Only §§2–7 (content model, cell/paragraph model, styles) are ODS-specific.
When text/presentation support is added, the same skeleton applies with:

| Type | mimetype | body element | root element names |
|---|---|---|---|
| Spreadsheet (this doc) | `application/vnd.oasis.opendocument.spreadsheet` | `office:spreadsheet` | `office:document{,-content,-styles,-meta,-settings}` |
| Text | `application/vnd.oasis.opendocument.text` | `office:text` | same pattern |
| Presentation | `application/vnd.oasis.opendocument.presentation` | `office:presentation` | same pattern |

Confirm each new type's exact mimetype string the same way this doc did (grep
`filter/source/config/fragments/types/*.xcu` for `MediaType`) rather than assuming — don't
copy these three from memory into code without re-verifying against that source of truth
at implementation time, in case of future spec revisions.
