<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Clean-room notes on OOXML SpreadsheetML

The `doc/ods-format.md` of the import filter: **facts about `.xlsx` that had to be measured
rather than read**, each recorded here *before* it reaches code. `doc/xlsx-import.md` is the
plan; this is the evidence it stands on.

The rule is the project's clean-room rule, unchanged. **ECMA-376 / ISO-IEC 29500 is the
specification.** LibreOffice's own filter (`sc/source/filter/oox/`) may be *read and cited by
`file:line`*, never copied, and a fact learned by reading it lands here with that citation
before it reaches a Rust file. LibreOffice is a conformance oracle and a corpus, never a
source. Excel is named freely — it is the format's name.

**Scope: reading, and only the XML form from Office 2007 onwards.** Not `.xls`, not `.xlsb`,
not SpreadsheetML 2003, and never writing. `doc/xlsx-import.md`'s "What this will not do" is
the full line.

## How to read the status markers

Every fact carries one, because the point of this document is to keep guesses out of the
reader:

- **`MEASURED`** — observed from a real file, with the command that produced it and the date.
  Reproducible.
- **`SPEC`** — stated by ECMA-376, cited by section, and *not yet* confirmed against a real
  file. Excel diverges from the spec often enough that this is a weaker claim than `MEASURED`.
- **`UNVERIFIED`** — written from memory or inference. **May not be implemented.** Same force
  as `doc/odt-format.md` §5's marker: it is a lead, not a fact.

A fact moves up the ladder; it never moves down quietly.

---

## 1. Flavours and namespaces

### 1.1 Transitional is what real files are — `MEASURED`

Measured 2026-09-14. `sheet/tests/data/kb/formula.fods` converted with the pinned oracle:

```sh
soffice --headless --convert-to xlsx formula.fods
unzip -p formula.xlsx xl/workbook.xml | head -c 900
```

`xl/workbook.xml` and `xl/worksheets/sheet1.xml` both carry, on the root element:

| Prefix | URI |
|---|---|
| (default) | `http://schemas.openxmlformats.org/spreadsheetml/2006/main` |
| `r` | `http://schemas.openxmlformats.org/officeDocument/2006/relationships` |
| `mc` | `http://schemas.openxmlformats.org/markup-compatibility/2006` |
| `xdr` | `http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing` |
| `x14`, `x15` | `http://schemas.microsoft.com/office/spreadsheetml/{2009/9,2010/11}/main` |
| `xr`, `xr2`, `xr6`, `xr10` | `http://schemas.microsoft.com/office/spreadsheetml/{2014,2015,2016}/revision*` |

`_rels/.rels` uses `http://schemas.openxmlformats.org/package/2006/relationships` for its own
namespace and `…/officeDocument/2006/relationships/officeDocument` as the `Type` of the
workbook relationship.

**Two things this measurement establishes.** First, the flavour: these are ECMA-376
Transitional URIs, and they are what the most minimal file this project can produce already
contains. Second, and the reason it is worth a section — *even this file declares seven
namespaces it makes no use of*, six of them Microsoft extensions. A reader that is not
tolerant of unknown namespaces by construction has no chance on a document somebody actually
worked in.

### 1.2 The Strict URIs — `MEASURED`

Written from memory first and then measured, which is the order this document exists to make
visible. The corpus turned out to contain three Strict workbooks:

```sh
for f in sc/qa/unit/data/xlsx/*.xlsx; do
    unzip -p "$f" xl/workbook.xml | head -c 2000 | grep -ql 'purl.oclc.org' && echo "$f"
done
# XlStartupExternal.xlsx, universal-content-strict.xlsx, user_defined_function.xlsx
```

From `universal-content-strict.xlsx`, measured 2026-09-14:

| | Strict |
|---|---|
| SpreadsheetML | `http://purl.oclc.org/ooxml/spreadsheetml/main` |
| `r:` attributes | `http://purl.oclc.org/ooxml/officeDocument/relationships` |
| Relationship `Type=` | `http://purl.oclc.org/ooxml/officeDocument/relationships/{officeDocument,worksheet,styles,theme,sharedStrings,calcChain,extendedProperties}` |
| OPC package rels | `http://schemas.openxmlformats.org/package/2006/relationships` — **unchanged**, confirming Part 2 does not vary |
| Markup compatibility | `http://schemas.openxmlformats.org/markup-compatibility/2006` — **unchanged**, Part 3 likewise |

Every URI written from memory was right, and two things were found that had not been guessed:

1. **`<workbook conformance="strict">`** — the workbook says so itself, as well as through its
   namespaces. Corroboration rather than the decision, since a Strict file need not carry it.
2. **One file carries both families at once.** The same `_rels/.rels` holds Strict types
   beside the OPC ones, plus a fourth relationship typed
   `http://schemas.openxmlformats.org/officedocument/2006/relationships/metadata/core-properties`
   — note the lower-case `officedocument`, which matches nothing in either family. So
   `Flavour::Mixed` is a real answer rather than a hypothetical one, and a misspelt type must
   come back "unrecognised, therefore ignored" rather than be guessed at. Both are tests in
   `ooxml/src/names.rs`.

### 1.3 Markup compatibility — `SPEC`

ECMA-376 Part 3. `mc:AlternateContent` holds one or more `mc:Choice Requires="…"` and at most
one `mc:Fallback`; a consumer takes the first `mc:Choice` whose required namespaces it all
understands, and otherwise the `mc:Fallback`. We understand no extension namespace, so **every
`mc:Choice` is skipped and the `mc:Fallback` is read in its place**.

**How common — `MEASURED`.** 15 of the corpus's 360 workbooks carry an `mc:AlternateContent`
in a worksheet part (2026-09-14, scanning `xl/worksheets/sheet*.xml` of every file under
`sc/qa/unit/data/{xlsx,xlsm}`). That is a floor rather than a rate: the count ignores
`xl/workbook.xml`, which `universal-content-strict.xlsx` shows also carries them, and the
corpus is minimal bug reproductions rather than documents somebody worked in.

The rule itself is exercised by fixtures rather than by the corpus — a `Choice` and a
`Fallback` holding *different* sheet lists, so taking the wrong one, or both, is a visible
failure rather than a subtle one (`xlsx/tests/fixtures.rs`).

### 1.4 What real producers write — `MEASURED`

Scanned across all 360 corpus workbooks on 2026-09-14. Each is one rule in the reader, and
each would otherwise have arrived as a bug report:

| Quirk | Files |
|---|---|
| a `<row>` with no `r` attribute | 1 (`tdf121887.xlsx`) |
| a `<c>` with no `r` attribute | 2 (`row-index-1-based.xlsx`, `tdf121887.xlsx`) |
| `xml:space` in `sharedStrings.xml` | **51** |
| `mc:AlternateContent` in a worksheet | 15 |

**`mc:MustUnderstand` is reported by URI — decided at X1.** The attribute holds prefixes, and a
prefix is a local alias that tells a bug report nothing, so `xlsx/src/xml.rs` resolves each one
while the declaring element's namespace scope is still live — the only moment it can be — and
the report carries `http://schemas.microsoft.com/office/spreadsheetml/2010/11/main` where the
file wrote `x15`. An unbound prefix is a malformed file and is reported as written.

The `xml:space` figure is the one worth sitting with: **one workbook in seven** has a shared
string whose leading or trailing space is meaningful, so a reader that trims text by default
corrupts a seventh of this corpus silently. `xlsx/src/xml.rs` turns quick-xml's `trim_text`
off for exactly that reason, which is a decision that would have looked like a detail without
the number beside it.

### 1.5 A part in UTF-16 — `SPEC`, `MEASURED`

ECMA-376 Part 2 lets a package's XML parts be UTF-8 or UTF-16, and XML 1.0 (§4.3.3,
Appendix F) tells the two apart by a byte-order mark (`FE FF`, `FF FE`) or, without one, by
the zero byte beside each ASCII character of `<?xml`. PhpSpreadsheet's test suite carries two
workbooks whose `xl/workbook.xml` alone is UTF-16BE, one with the mark and one without
(`tests/data/Reader/XLSX/utf16be{,.bom}.xlsx`); the oracle opens both, and the import used to
refuse them. `grind_ooxml::Package::part` turns such a part into UTF-8 before any parser sees
it, so the transcoding is shared with the `.docx` filter. An unpaired surrogate becomes U+FFFD.

---

## 2. Values and dates

### 2.1 The 1900 leap-year bug — `MEASURED`

ECMA-376 Part 1 §18.17.4: in the 1900 system serial 1 is 1900-01-01 **and** 1900 is treated as a
leap year, so serial 60 is 1900-02-29. ODF's default epoch is 1899-12-30, so the two agree from
serial 61 (1900-03-01) onwards and are one day apart below it. `xlsx/src/dates.rs` holds the
table and applies it: a **date** cell in a 1900 workbook with a serial in `[0, 60)` gains one
day; everything else is carried unchanged.

Measured on 2026-09-19 with loop D (`xlsx/tests/loop_d.rs`) against the pinned oracle
(LibreOffice 26.2.5.2, `ci/libreoffice-image`) over `values/dates-1900.xlsx`:

| Excel serial | Excel means | this import | the oracle |
|---|---|---|---|
| 1 | 1900-01-01 | 1900-01-01 | **1899-12-31** |
| 2 | 1900-01-02 | 1900-01-02 | **1900-01-01** |
| 59 | 1900-02-28 | 1900-02-28 | **1900-02-27** |
| 60 | 1900-02-29, which does not exist | 1900-02-28 | 1900-02-28 |
| 61 | 1900-03-01 | 1900-03-01 | 1900-03-01 |

The oracle applies **no** correction, so everything before 1900-03-01 arrives a day early; the
generated corpus's manifest had already recorded the same in an `oracle` field (measured
2026-09-14), and loop D names it as a divergence rather than a failure. Serial 60 has no right
answer, and this import leaves it where the oracle does — on the same day as 59 — which keeps
the mapping monotone and puts a real date beside the one that was meant.

**Only a date is corrected.** A *time* format makes the whole serial a duration — 1 under
`[h]:mm:ss` is `PT24H` in either system, with no epoch in it (`values/times.xlsx`) — and a
number under a numeric format is a number (`values/date-vs-number.xlsx`, where one `<v>` is
four different things under four formats).

### 2.2 Cell types — `MEASURED`

ECMA-376 §18.18.11 (`ST_CellType`), mapped onto `CellValue` as `doc/xlsx-import.md` Part II §2
tabulates it, and held there by the generated corpus: `values/types.xlsx` has one cell of each of
the seven, and loop D agrees with the oracle about all of them but one — `t="e"` holding `#REF!`,
which the oracle turns into the formula `of:=#ref!` and evaluates to `#NAME?` (the other five
error values survive). `t` defaults to `n`, and `t="d"` (ISO 8601, 2nd edition) is written by
producers other than Excel.

### 2.3 What the oracle does with values that this import does not — `MEASURED`

Everything loop D's pinned run named on 2026-09-19, beside the two above. Each is a construct,
and each is asserted to still occur, so the list cannot go stale silently:

- **It recalculates.** A formula's cached `<v>` is replaced by the oracle's own evaluation on
  load: `formulas/shared-groups.xlsx` caches C2 = 4 and the oracle writes 6 (= A2+B2). Why it
  recalculates these files is not measured and not needed; that it does is. X2 carries the
  formula and this does not change: the oracle still evaluates on load, so the two numbers
  still come from two evaluators and a formula cell's *value* stays out of loop D.
- **An empty string is dropped.** `<t/>` is a string cell with no text; the oracle writes an
  empty cell.
- **A sheet name it does not allow drops the sheet**, cells and all — `Has[Brackets]` and
  `Has/Slash` in `document/sheets.xlsx`.
- **An external link's cache becomes a sheet**, named `'file:///…'#Sheet1`.
- **A part reached through `\` is not found**; the sheet arrives, empty.
- **A pivot table's output is regenerated**, with the oracle's own labels (`Total Result`).

### 2.4 Formula text: the three spellings the oracle differs in — `MEASURED`

Read out of `manifest.json`'s own `oracle` fields and confirmed against the pinned oracle's
output on 2026-09-20. Each is a difference in *spelling*, not in meaning, and each is why loop D
compares values and the generated corpus's manifest is the oracle for formula text:

| ours | the oracle's | what it is |
|---|---|---|
| `[Data.A1]` | `[$Data.A1]` | Excel has no sheet-relative form to distinguish, so both readings are defensible |
| `#REF!` | `[#REF!]` | §5.8's bracketed reference error and §5.12's constant error are one `Expr::Error` in this core, and its serialiser writes the name |
| `NOSUCHFUNCTION(…)` | `nosuchfunction(…)` | the oracle lower-cases a name it does not know |
| `XLOOKUP(…)` | `COM.MICROSOFT.XLOOKUP(…)` | it namespaces a function that is not OpenFormula's; this filter takes the `_xlfn.` marker off and leaves the name |

### 2.5 What producers write where a string delimiter belongs — `MEASURED`

`sc/qa/unit/data/xlsx/tdf165886.xlsx` writes `OR(D1=0,D1<>““)` — typographic quotation marks,
four spellings of them, where `"` belongs. They are not string delimiters in Excel's grammar
either, and the file is a LibreOffice bug reproduction rather than something a spreadsheet
produced. Twelve of the fifteen expressions X2's translator refuses as unreadable across the
whole 362-workbook corpus are in this one file.

### 2.6 Escaped characters in strings — `SPEC` (§22.9.2.19), `MEASURED`

`ST_Xstring` spells a character XML cannot carry as `_xHHHH_`, four hex digits of a UTF-16 code
unit, and a literal `_x` that would read as one as `_x005F_x`. Measured 2026-10-26 against
LibreOffice 26.8.1.1, in a `<t>` of an inline string, with calamine's `has_x000D_.xlsx` showing
the same for a shared one:

| Written | The oracle's cell |
|---|---|
| `a_x0041_b`, `e_x00E9_e` | `aAb`, `eée` |
| `p_x000d_q` | `p`, CR, `q` — the hex is either case |
| `s_xD83D__xDE00_s` | `s😀s` — two code units, one character |
| `_x005F_x0041_`, `_x005f_x0041_` | `_x0041_` |
| `x_x000D_` + LF + `y` | two paragraphs, `x` and `y` — CR LF is one line break |
| `lf_x000A_lf`, `t_x0009_t` | two paragraphs; a tab |
| `nul_x0000_end` | `nulend` |
| `Data_x001B_[32m1` (rust_xlsxwriter's `escapes09.xlsx`) | `Data[32m1` — a control character goes |
| `short_x41_`, `bad_xZZZZ_` | unchanged |

An unpaired surrogate has no character, and the oracle drops it: PhpSpreadsheet's
`issue.4724.xlsx` writes `9_xDC05_` and the oracle's cell is `9`.

### 2.7 Array formulas — `MEASURED` (2026-12-05, LibreOffice 26.8)

`formulas/excluded-classes.xlsx` (the generated corpus) writes an array formula as `<f t="array"
ref="E2:E4">A1:A3*2</f>` on the top-left cell of the range it fills, with that cell's cached
`<v>`; the range's other cells are plain `<c r="E3"><v>42</v></c>`, no `<f>`. A one-cell array
names its own cell twice, `ref="E1:E1"`. Converted by the oracle, every `t="array"` becomes an
ODF array formula over its `ref` — `table:number-matrix-columns-spanned`/`-rows-spanned`, one
cell's included — with the expression translated as any other formula is
(`doc/ods-format.md` §4.4). The oracle recalculates on load: E1's cached 198 for
`SUM(A1:C3*2)` over 11–33 comes back 396, which is the sum.

---

## 3. Number formats

### 3.1 Built-in ids 0–49 — `SPEC` (§18.8.30), `MEASURED` against the oracle

The spec lists literal codes; Excel renders several of them in the user's locale, so the
mapping this filter wants is **by meaning**, not by code.

**Which ids make a number a date or a time** (X1's half): 14–17 and 22 are dates, 18–21 and
45–47 are times, and every other id is a number. Measured by `numfmt/builtins.xlsx` (one cell
per id) against both the manifest and the pinned oracle, 2026-09-19.

**The East Asian ids (27–36, 50–58) — `SPEC`, and `MEASURED` in the wild.** §18.8.30 lists them
once per UI language, in four tables: zh-TW, zh-CN, ja-JP, ko-KR. The code differs by language
and the file does not say which one wrote it, but read side by side the four agree on what most
of them *are*:

| ids | zh-TW | zh-CN | ja-JP | ko-KR | counted as |
|---|---|---|---|---|---|
| 27–31, 36, 50, 51, 54, 57, 58 | date | date | date | date | a date, spelled `yyyy-mm-dd` |
| 32 | `hh"時"mm"分"` | `h"时"mm"分"` | `h"時"mm"分"` | `h"시" mm"분"` | a time, `h:mm` |
| 33 | the same with seconds | | | | a time, `h:mm:ss` |
| 34, 35, 55, 56 | time | time | date | date | nothing: the serial shows |
| 52, 53 | time | date | date | date | nothing |

The spelling follows id 14's reason (below): ISO is the date every locale reads the same way.
Where the four disagree, the cell keeps its serial as a plain number — visible and recoverable
rather than a wrong date — and the import counts `UnknownBuiltin`. These ids are not only East
Asian Excel's: PhpSpreadsheet's `issue.3654.xlsx`, a workbook in euros, puts id 58 on a column of
dates, and the oracle shows them as dates; so does calamine's `date_east_asian.xlsx`, one cell
per id (2026-11-17).

**What each id becomes** (X3's half). Measured by converting `numfmt/builtins.xlsx` with the
oracle and reading the `number:*-style` each cell's style points at, 2026-09-20. The oracle
translates a built-in by **interpreting its literal code**, with the locale applied to the date
ones: id 14 (`mm-dd-yy`) comes out as `m/d/yyyy` from an en-US machine, and would come out
differently from a German one. So `xlsx/src/numfmt.rs` keeps a code per id and runs the ordinary
parser over it, with three departures, each of which is a decision rather than a measurement:

| id(s) | the table's code | what this filter uses | why |
|---|---|---|---|
| 14, 22 | `mm-dd-yy`, `m/d/yy h:mm` | `yyyy-mm-dd`, `yyyy-mm-dd hh:mm` | the oracle's answer is a fact about the converting machine; ISO means the same day everywhere, which is `date.rs`'s own reason. Loop D names the difference |
| 47 | `mmss.0` | `mm:ss.0` | minutes and seconds run together are a spelling this model does not produce; the oracle inserts the same separator |
| 5–8, 41–44 | `"$"#,##0_);("$"#,##0)` … | **nothing** | the symbol is the *reader's* locale and appears nowhere in the file. `Unspellable::LocaleCurrency`, counted |

Ids 11 and 48 (`0.00E+00`, `##0.0E+0`) are carried by the oracle as
`number:scientific-number`, and arrive here as `Part::Scientific` the same way: decimals and
integer zeros as `0.00` reads them, the exponent's zeros, its sign shown or not, and an interval
of one step per placeholder before the point (`doc/ods-format.md` §5.2). Ids 12, 13 and 46 are
carried as `number:fraction` and `number:truncate-on-overflow="false"`, and arrive as
`Part::Fraction` and `Format::elapsed`. Everything else — 1–4, 9, 10, 15–21, 37–40, 45,
49 — comes through as the oracle spells it, checked cell by cell by converting both sides to CSV
and diffing them.

### 3.2 Format code grammar — `SPEC`, and one rule `MEASURED`

§18.8.31. The pieces the parser must handle are listed in `doc/xlsx-import.md` Part II §4.
What is *not* spec is how Excel resolves a four-section code against ODF's two-branch
`style:map`; that is a measurement and goes here.

**`m` is a month or minutes by position — `MEASURED`.** `m` and `mm` are minutes when the
nearest date/time token before them is an hour (`h:mm`, `[h]:mm`) or the nearest after is a
second (`mm:ss`), and a month everywhere else; three or more `m` are always a month.
`numfmt/datetime-codes.xlsx` has one cell per spelling and the manifest and the oracle agree:
`m`, `mm`, `mmm`, `mmmm` and `mmmmm` alone are months, so the cell is a **date**. The first
version of `numfmt::classify` read a lone `m` as minutes — "no year or day beside it, so no
month for it to be" — and was caught by that fixture on 2026-09-19. The same rule makes
`[$-407]TT.MM.JJJJ` (German letters for day and year, which are not tokens) a date, because
what is left is a lone `MM`.

### 3.3 `applyNumberFormat` — `SPEC`, and its sibling `MEASURED`

On a `<cellXfs>` entry it says whether the cell format overrides its parent cell style; the
`numFmtId` it carries is the one in effect either way (§18.8.45), and `xlsx/src/styles.rs`
does not consult it. Not yet asked of the corpus whether any producer disagrees about this flag
— but its sibling `applyFont` was measured at X4, and the oracle reads it the same way (§4.4).

### 3.4 Sections, and which one becomes the style — `MEASURED`

Excel's code has up to four sections (`positive;negative;zero;text`) plus optional conditions;
ODF has one style with `style:map` branches, first match wins (§16.3). How the two meet is not
in either spec. Measured by converting `numfmt/sections.xlsx` and `numfmt/conditions.xlsx` with
the oracle and reading what it wrote, 2026-09-20 — the style is always the **fallback**, the
section that applies when no condition holds:

| sections | the style | the maps |
|---|---|---|
| `pos` | `pos` | — |
| `pos;neg` | `neg` | `value()>=0` → `pos` |
| `pos;neg;zero` | `zero` | `value()>0` → `pos`, `value()<0` → `neg` |
| `pos;neg;zero;text` | `text`, as a `number:text-style` | the three above |
| any with `[>=100]`-style conditions | the last section carrying no condition | each conditioned section, in order |

Two consequences worth writing down, both measured by converting the oracle's own output to
CSV and reading the rendered text:

- **A condition is not a loss.** `doc/xlsx-import.md` Part II §4 expected to drop `[>=100]`;
  §16.3's `style:condition` is the same six operators, so every condition in
  `numfmt/conditions.xlsx` comes through exactly.
- **An empty section hides what it covers.** `0.0;;` becomes a style with no parts at all and
  two maps, which renders as nothing — the oracle writes `<number:text/>` and means the same.

**Where ODF's renderers differ from Excel — `MEASURED`.** For `[>=100]#,##0;0.00` at −50 the
oracle renders `50.00`, unsigned: a style carrying any `style:map` spells its own sign, and the
fallback of a *conditional* code carries none. Excel signs it. This build agrees with the
oracle, because the rule is ODF's rather than this filter's (`doc/ods-format.md` §5.2).

### 3.5 Date and time pieces — `MEASURED`

From the same conversion of `numfmt/datetime-codes.xlsx`, one cell per spelling. The lengths are
§18.8.31's and the parts are the oracle's:

| code | `Part` | note |
|---|---|---|
| `yy`, `yyyy` | `Year { long }` | three or more `y` is long |
| `m`, `mm` | `Month { long }` | numeric; and see §3.2 for when it is minutes instead |
| `mmm`, `mmmm` | `Month { textual, long }` | `Mar`, `March` |
| `mmmmm` | `Month { textual, short }` | the month's **initial** in Excel; neither ODF nor the oracle has it, and both render `Mar` |
| `d`, `dd` | `Day { long }` | |
| `ddd`, `dddd` | `DayOfWeek { long }` | a weekday, not a wider day |
| `h`, `hh` | `Hours { long }` | |
| `s`, `ss` | `Seconds { long }` | |
| `ss.0`, `ss.000` | `Seconds { decimals }` | the point and the zeros belong to the seconds, not to a literal |
| `[h]`, `[mm]`, `[s].00` | the unit, and `Format::elapsed` | only as the first unit, and not beside a date |
| `# ?/?`, `??/16` | `Fraction` | alone but for literal text; `doc/ods-format.md` §5.2 |
| `AM/PM` | `AmPm` | and it is what makes the hours a 12-hour clock |
| `A/P` | `AmPm` | the one-letter marker has no ODF spelling |
| `[$€-407]` | `Currency("€")` | the symbol carries; the LCID does not |

### 3.6 What has no `Part` at all — `MEASURED`

The oracle writes `number:fill-character` and its own `loext:blank-width-char`;
`grind_sheet::numfmt::Part` has neither, and inventing one is a decision about the core's
format model rather than about an import filter. Fractions and elapsed time were two (2026-12-23),
and before them (2026-11-28) a trailing comma's
**thousands factor** is `Part::Number`'s `display_factor`, ODF's `number:display-factor` — the
ONS's labour-market workbooks show every level as `#,##0,` under a heading reading *(000s)*, and
the oracle shows 26232074.6 as `26,232`. Four commas or more are past what the field holds and
are still refused.
`grind_xlsx::numfmt::Unspellable` is the list, and it is split in two by one question — *would
losing this piece misstate the number?* A fraction in a percentage, an elapsed count that is not
the first unit and a `General` section beside others all would, so the cell's **whole** format is
dropped and it shows its plain value; a fill character, a blank-width pad, a `[Color N]` colour (§3.7), the
one-letter month and meridiem markers and a format's LCID would not, so the format is carried
without them. Either way the class is counted per cell in the report, and
`xlsx/tests/ooxmlgen.rs`'s `UNSPELLABLE` table holds each one to a fixture that still fails.

### 3.7 Colours in a format code — `MEASURED`

Measured 2026-10-05 by converting one cell per `[Name]0` code to `.fods` with LibreOffice 26.8.
A section's colour becomes `<style:text-properties fo:color="…"/>`, the first child of that
section's own `number:*-style` — on the branch for a `[Red]` negative, not on the style the cell
names (`doc/ods-format.md` §5.2). The eight names are fixed colours: `[Black]` `#000000`,
`[Blue]` `#0000ff`, `[Cyan]` `#00ffff`, `[Green]` `#00ff00`, `[Magenta]` `#ff00ff`, `[Red]`
`#ff0000`, `[White]` `#ffffff`, `[Yellow]` `#ffff00`.

`[Color N]` is ECMA-376's index into the workbook's palette (§18.8.31), and the oracle does not
read it that way: `[Color3]`, `[Color10]` and `[Color56]` came out `#1c1c1c`, `#dddddd` and
`#8e86ae`, none of them the default palette's entries. With the source and the oracle
disagreeing, this filter counts it (`Unspellable::Colour`) rather than pick.

### 3.8 Text between placeholders — `SPEC`, and its conversion `MEASURED`

§18.8.31 gives a section one value, and every `#`, `0` and `?` in it is a digit of that one
number: `000-00-0000` is nine digits with two hyphens among them, not three numbers.
LibreOffice 26.8 converts `#,##0.000" "###" "###` (`sc/qa/unit/data/xlsx/
embedded-text-in-decimal.xlsx`) into one `number:number` with nine decimal places, a minimum of
three, and two `number:embedded-text` children at positions `-4` and `-7`, and shows
6543210.12345678 as `6,543,210.123 456 78` (measured 2026-10-06; the position rule is
`doc/ods-format.md` §5.2). This filter writes the same: a run of placeholders following an
earlier one with nothing but literal text between them extends that number, and the text
becomes embedded text — among the whole digits until the decimal point has been seen, among
the decimals after it.

---

## 4. Styles and geometry

Everything in this section was measured on 2026-09-21 against **LibreOffice 26.8.0.3** — the
oracle on this machine, not the image CI uses — by converting each fixture with
`soffice --headless --convert-to fods` and reading the automatic style every cell's
`table:style-name` points at. The `styles/` and `geometry/` fixtures of the generated corpus
are the inputs, and three workbooks were generated for the purpose (§4.1, §4.2, §4.5); the
commands are beside each fact. Loop D holds every one of them to the pinned oracle in CI,
which is where a difference between the two versions would surface.

### 4.1 Indexed colours — `MEASURED`

ECMA-376 §18.8.27's legacy palette, **read back rather than transcribed**: a workbook with one
font per index 0–65, one cell per font, converted and read. Indices 0–7 repeat as 8–15, and
16–63 are the Excel 97 palette; `xlsx/src/color.rs`'s `PALETTE` is the result. Two notes:

- 0 and 8 came back with no `fo:color` at all — black is the default ink, so the oracle wrote
  nothing — and are black in the table, which is what §18.8.27 says.
- **64 and 65 are the system's foreground and background**, not palette entries. The oracle
  resolves them inconsistently: as no colour on a plain font, as `#000000` and `#ffffff` in
  `styles/colors.xlsx` B12 and B13. Both are ODF's *automatic* colour, and this filter carries
  them as no colour — a fixed black is black text on a dark theme. Loop D names it.

A workbook's own `<colors><indexedColors>` replaces the table entry for entry (§18.8.27); it
is read, and a slot that will not parse keeps its place so the indices after it still mean what
the file meant. `SPEC`: no fixture carries one yet.

### 4.2 Theme colours and tint — `MEASURED`

**Slot order.** A `theme` attribute counts `lt1, dk1, lt2, dk2, accent1…accent6, hlink,
folHlink`; the scheme lists `dk1, lt1, dk2, lt2, …`. Measured: theme 0 is `#ffffff` and theme 1
`#000000` in `styles/colors.xlsx`, whose scheme puts `dk1` first — and every accent comes
through by its own index. A reader that indexes the scheme in document order gets white and
black backwards and everything else right.

A `sysClr` is read by its `lastClr`, the value it had when the file was saved.

**Tint.** ECMA-376's formula moves the colour's HSL luminance: `L × (1 + tint)` below zero,
`L × (1 − tint) + tint` above. Hue and saturation are untouched. A workbook with every theme
slot under tints −0.5, −0.25, 0.2, 0.4, 0.6 and 0.8 — 72 colours — plus `colors.xlsx`'s own
three non-zero tints of accent1, 75 in all, converted and read back:

| arithmetic | exact | off |
|---|---|---|
| floating point, rounded half up — **what `color::tint` does** | 69 | 6, each by one step in one channel or two |
| floating point, truncated | 24 | 51 |
| integer HLS, `HLSMAX` 255 | 21 | 54 |
| integer HLS, `HLSMAX` 240 (the Windows routine) | 15 | 60 |

No quantisation tried reproduces all 75, so the oracle rounds somewhere the specification does
not say to. The float formula is the specification's and is kept; loop D names the one-step
difference. Accent1 (`4472C4`) at 0.5 is one of the six: `#a2b9e2` here, `#a1b8e1` there.

**No theme.** `styles/borders.xlsx` names `theme="4"` on two edges and has no theme part. The
oracle draws the edges `#ffffff`, and for the same reference on a *font* writes no colour at
all — two guesses. This filter makes none: the colour is unresolved, the edge is drawn in the
ink, and the cell is counted as `Dropped::ThemeColor`, which is what that kind means.

**Strict's DrawingML namespace is `UNVERIFIED`.** The Transitional one,
`http://schemas.openxmlformats.org/drawingml/2006/main`, is read out of `colors.xlsx`; no
workbook this project holds has a Strict theme, so a Strict theme is not read and its colours
are counted as unresolved. `ooxml/src/names.rs` has the reason beside the constant.

### 4.3 Borders — `MEASURED`

`styles/borders.xlsx` has every style on every side and on one side. The oracle's widths:

| Excel | the oracle | this filter |
|---|---|---|
| `thin` | `0.74pt solid` | `0.74pt solid` |
| `medium` | `1.76pt solid` | `1.76pt solid` |
| `thick` | `2.49pt solid` | `2.49pt solid` |
| `hair` | `0.06pt solid` | `0.06pt solid` |
| `double` | `1.76pt double-thin` + `style:border-line-width` | `1.76pt double` |
| `dotted` | `0.74pt dotted` | `0.74pt dotted` |
| `dashed` | `0.74pt fine-dashed` | `0.74pt dashed` |
| `dashDot`, `dashDotDot` | `0.74pt dash-dot`, `dash-dot-dot` | `0.74pt dashed`, counted |
| `mediumDashed` | `1.76pt dashed` | `1.76pt dashed` |
| `mediumDashDot`, `mediumDashDotDot` | `1.76pt dash-dot`, `dash-dot-dot` | `1.76pt dashed`, counted |
| `slantDashDot` | `1.76pt fine-dashed` | `1.76pt dashed`, counted |

The widths are the oracle's. The *lines* are not: `fo:border` is XSL-FO's shorthand (ODF Part 3
§20.183), whose line styles include `solid`, `dotted`, `dashed` and `double` and not
LibreOffice's `fine-dashed`, `dash-dot`, `dash-dot-dot` or `double-thin`. A dash pattern XSL-FO
has no name for is drawn `dashed` and counted as `Appearance::BorderPattern`.

An edge with no `<color>`, or `auto`, is `#000000`: ODF's border has no automatic colour, and
the oracle writes black. `diagonalUp`/`diagonalDown` with a `<diagonal>` line become the
oracle's `style:diagonal-bl-tr`/`-tl-br`, which `CellStyle` does not carry — counted.

### 4.4 Which ids a cell format uses — `MEASURED`

`styles/named-styles.xlsx` A5's cell format names `fontId="3"` (bold), `xfId="1"` (the
`Heading 1` style, 16pt navy) and `applyFont="0"`. The corpus's note expects the heading's font
to win. The oracle draws A5 in the cell format's own bold at 11pt: **the `applyX` flags do not
switch a cell format's own ids off.** The same reading §3.3 takes for `applyNumberFormat`, now
measured for one flag rather than specified for another, and the one that makes a `<cellXfs>`
entry mean one thing. An id the entry leaves out comes from the named style `xfId` points at.

**A named style's `applyAlignment="0"` means it sets no alignment** — `MEASURED` 2026-10-26
(rust_xlsxwriter's `hyperlink28.xlsx`, written by Excel): Excel's built-in `Hyperlink` style is a
`<cellStyleXfs>` entry carrying `<alignment vertical="top"/>` and `applyAlignment="0"`, and a cell
format naming it with no `<alignment>` of its own. The oracle draws the cell bottom-aligned —
with the cell format's `applyAlignment` at `1`, at `0` and left out alike — and its own
`Hyperlink` style has no vertical alignment. A style's flag says whether the style has the
property at all; Excel's style dialog shows Alignment unticked for `Hyperlink`.

A `<row s="…" customFormat="1">`'s style reaches every cell in the row that names none:
`geometry/rows.xlsx` A10 has no `s` and the oracle draws it in its row's bold. `SPEC`
(§18.3.1.73) for the `customFormat` condition. **A `<col style>` reaches them too, below a row's**
— `MEASURED` 2026-10-26 (rust_xlsxwriter's `row_col_format08.xlsx`, column A italic, with a row
3 holding `A3` and `B3` with no `s` and a row 4 with `s` bold under `customFormat` holding `A4`
with none): the oracle draws `A3` italic, `B3` plain and `A4` bold.

**What the oracle writes on every cell.** Every automatic style it writes spells the defaults
out — `fo:font-size="11pt"`, `fo:font-style="normal"`, `fo:font-weight`,
`fo:wrap-option="no-wrap"`, `style:vertical-align="bottom"` — on cells that set none of them.
Loop D normalises those away before comparing. A workbook whose cell styles include no `Normal`
(`named-styles.xlsx` declares only `Heading 1` and `Note`) leaves the oracle's `Default` cell
style at LibreOffice's own 10pt, so its `11pt` on each cell is a real statement against that;
this filter's default is the workbook's default font, which is 11pt, and writes none.

### 4.5 Column width — `MEASURED`, and a fact about the converting machine

ECMA-376 §18.3.1.13 counts `<col width>` in the maximum digit width of the default font, and
takes Calibri 11 at 96 dpi — seven pixels — as its worked example. Excel's default column is
`width="9.140625"`: 64/7 truncated to a 256th, the 64-pixel column the UI calls 8.43.

The oracle's widths, from `geometry/columns.xlsx`: 4 → 0.389in, 20 → 1.9445in, 50.5 →
4.9098in — **exactly `width × 7pt`**. Changing the fixture's default font to 20pt Arial moved
them to `width × 12.75pt`. The converting machine had nine fonts, all DejaVu (`fc-list`), and
DejaVu Sans's digit is 0.636 em: 7.0pt at 11pt, 12.7pt at 20pt. So the oracle measures the
digit **in whatever font the machine substitutes for the default one**, in points, with no
padding — its widths are a fact about the converting machine, the way id 14's date order is
(§3.1). Calibri itself is 5.58pt at 11pt, so the same workbook converted on a machine with
Calibri or Carlito would come out a fifth narrower.

**The font it substitutes, by image** — `MEASURED` 2026-12-24, `geometry/columns.xlsx` with its
default font named as below, `width="4"` converted to `.fods` in each image and divided by four:

| Default font | 26.2.5.2 (`sha256:adb88646…`, DejaVu only) | 26.8.3.1 (`sha256:d0833cd0…`, Liberation 2 only) |
|---|---|---|
| none stated, Calibri 11, Cambria 11, Courier New 11, a name no font has | 7.00pt, DejaVu Sans | 6.60pt, Liberation **Mono** (0.600 em) |
| Arial 11 | 7.00pt | 6.10pt, Liberation Sans (0.555 em) |
| Times New Roman 11 | 7.00pt | 5.50pt, Liberation Serif (0.500 em) |
| Calibri 20, Arial 20 | 12.75pt, 12.75pt | 12.00pt, 11.15pt |

The rule is the same in both versions; the fonts moved. A name the newer image has no match for is
set in Liberation Mono (`fc-match Calibri` says so too), so a workbook in Calibri 11 has columns
6.60pt a digit there against this filter's 5.25pt: 1.257 times as wide, which is the ratio loop D names.

This filter uses the specification's reading: `width × MDW` pixels at 96 dpi, which makes
Excel's default column 16.93 mm, two-thirds of an inch, and every width three-quarters of that
oracle's.

**Excel's MDW per font — `MEASURED` 2026-10-26** from Excel's own files. Excel stores a column
dragged to *n* pixels as `n / MDW` truncated to a 256th, so with the right MDW `width × MDW` lies
within `MDW/256` below a whole number for every `customWidth` column of a workbook. Over 280
workbooks from public test corpora (Apache POI, ClosedXML, PhpSpreadsheet, calamine, pandas,
exceljs) whose `docProps/app.xml` names Microsoft Excel, keyed on `<fonts>`' first font:

| Default font | Workbooks | Consistent MDW | `round(digit em × pt × 96/72)` |
|---|---|---|---|
| Calibri 11 | 181 | 7 (128) | 0.5068 → 7.43 → 7 |
| Arial 10 | 40 | 7 (35) | 0.5562 → 7.42 → 7 |
| Arial 8 | 5 | 6 (5) | 5.93 → 6 |
| Arial 11 | 7 | 8 (5) | 8.16 → 8 |
| Arial 12, 16, 18 | 1 each | 9, 12, 13 | 8.90, 11.87, 13.35 |
| Calibri 12 | 4 | 8 (2) | 8.11 → 8 |

A count below the total is workbooks some other writer touched. Arial 8 rules out truncating
instead of rounding. The digit's advance is read from the metric-compatible free fonts —
Carlito for Calibri (1038/2048 em), Liberation Sans for Arial and Helvetica (1139/2048),
Liberation Serif for Times New Roman (1024/2048), Caladea for Cambria (554/1000), Liberation Sans
Narrow for Arial Narrow (934/2048), Liberation Mono for Courier New (1229/2048) — whose advance
widths match by design. A default font outside that list keeps Calibri 11's seven
(`grind_xlsx::sheet::DIGIT_PX`).

Excel for Mac counts the same widths in points: `Microsoft Macintosh Excel` workbooks are
consistent with MDW 6 for Calibri 11 (6 of 7), Calibri 12 (7 of 7) and Arial 10, and 5 for
Calibri 10 — `round(digit em × pt)`, 72 dpi. The same file is a sixth wider on a Mac than on
Windows; this filter takes the specification's 96 dpi whoever wrote the file.

A hidden column at `width="0"` arrives from the oracle at its own default width; this filter
hides it and gives it none. A `<col>` running further than `grind_sheet::MAX_TRACK_RUN` columns,
and `<sheetFormatPr defaultColWidth>`, are carried onto the columns the sheet uses that no
`<col>` mentions — LibreOffice's own `.xlsx` writes `defaultColWidth="11.53515625"` on every
sheet — and no further.

### 4.6 Row height — `MEASURED`

Points, and the oracle agrees to its own rounding: 15 → 0.2083in, 7.5 → 0.1043in, 120.75 →
1.6772in, 409 → 5.6807in (`geometry/rows.xlsx`). Carried as the row's own where
`customHeight="1"`; a height without it is Excel's measurement of the row's content, carried as
a measured height the content may outgrow, as LibreOffice's `style:use-optimal-row-height` is
(`doc/ods-format.md` §5.4) — the oracle measures such a row again in its own fonts.

`<sheetFormatPr customHeight="1" defaultRowHeight="15.75"/>` — a default the author fixed — is
every row's that states no `ht`: the oracle's conversion of such a sheet (an online spreadsheet
CMS's export, 2026-10-26, not vendored) gives all of them 0.2189in, 15.75pt, where its 10pt
Arial would otherwise make them 0.178in. Without `customHeight` the default is Excel's
measurement of the font, which a shell makes again.

`ht="0" customHeight="1"`, not hidden: invisible in Excel. The oracle ignores the height and
shows the row at the default. ODF's `style:row-height` is a `positiveLength` (the schema), so
zero cannot be written; this filter hides the row and counts `Appearance::ZeroSize`. A hidden
row with a height (row 7, 25pt) keeps it: unhiding restores 25pt, as in Excel.

### 4.7 Alignment — `MEASURED`

From `styles/alignment.xlsx`:

| Excel | the oracle | this filter |
|---|---|---|
| `general` | no `fo:text-align`, `text-align-source="value-type"` | nothing |
| `left`, `center`, `right`, `justify` | `start`, `center`, `end`, `justify` | the same |
| `fill` | `start` + `style:repeat-content="true"` | `start`, counted |
| `centerContinuous` | `center` | `center`, counted — it spans the empty cells to its right |
| `distributed` | `justify` + `css3t:text-justify="distribute"` | `justify`, counted |
| vertical `top`, `center`, `bottom` | `top`, `middle`, `bottom` | the same |
| vertical `justify`, `distributed` | `justify`, and wrapping on | nothing, counted — not an ODF value |
| `wrapText` | `fo:wrap-option="wrap"` | the same |
| `shrinkToFit` | `style:shrink-to-fit="true"` | counted |
| `indent` | `fo:margin-left`, 0.1457in per level | counted |
| `textRotation` 45, 90, 135, 180 | `style:rotation-angle` 45, 90, 315, 270 | counted |
| `textRotation` 255 | `style:direction="ttb"` | counted |

ODF's cell `style:vertical-align` is `top | middle | bottom | automatic` (the 1.4 schema), so
the oracle's `justify` there is its own. It also adds `fo:text-align` to a rotated cell whose
`horizontal` is `general` — `start` or `end` by the angle — which the file does not say.

### 4.8 Fills — `MEASURED`

`solid`'s colour is its `fgColor` — the pattern's ink — which is the whole translation. The
oracle **blends** every other pattern into one colour by coverage (`darkGray` over accent1 is
`#668dd9`) and a gradient into its midpoint (`#7f0080`); this filter carries no background and
counts the fill, which is the corpus's own instruction. `patternType` absent is `none` (§18.8.32).

### 4.9 What has no home

Everything above that ends "counted" is `grind_xlsx::Appearance`, one class per piece, in
`Report::appearance_lost`. Two style losses were named before that enum existed and keep their
`Dropped` names because the corpus asks for them by those: a font family other than the default
font's (`FontFamily`, which `grind_sheet::style` refuses on purpose, §5.4 of `ods-format.md`)
and a theme colour with no theme (`ThemeColor`). Underline, strikethrough and a text position
are not in `CellStyle` and are counted rather than carried — `grind_text::style::CharStyle` has
all three, so the vocabulary exists in the suite, and adding them to a cell is a decision about
the spreadsheet's model rather than about this filter.

---

### 4.10 Merged cells — `MEASURED`

Measured 2026-10-04 with `unzip -p <file> xl/worksheets/sheet1.xml`, over the corpus's
`document/merged-cells.xlsx` (written by the Open XML SDK) and an online spreadsheet's export of
a checklist (not vendored; `xlsx/tests/checklist.rs` rebuilds its shape):

- `<mergeCells>` follows `<sheetData>`, with one `<mergeCell ref="B2:D2"/>` per merged range.
  The value is in the top-left cell. Every other cell of the range may still be spelled, with
  a style of its own, and the export spells them. It gives a merged section header's covered
  cell the border the merged area is drawn with.
- A one-cell `ref` (`F1:F1`) occurs, and is no merge (`document/merged-cells.xlsx`'s own note).
  A merge needs no cell under it (`H1:I2` over nothing), and a whole-row merge (`A11:XFD11`)
  is a range of 16,384 columns. Both are carried as the range they name.
- Two `ref`s overlapping: `UNVERIFIED` whether Excel opens such a file. The import counts the
  second as `Dropped::MergedCells` rather than guessing which one was meant, which needs no
  answer.
- **The frame of a merge** — `MEASURED` 2026-10-26 (LibreOffice 26.8.1.1, a hand-built `A1:C3`
  merge whose cells carry different borders): the oracle's merged cell keeps the top-left
  cell's left and top edges and takes its **right edge from the top-right cell** (`C1`'s, not
  `C2`'s or `C3`'s) and its **bottom edge from the bottom-left cell** (`A3`'s, not `B3`'s or
  `C3`'s). Excel draws a merge's outline from the cells along it; ODF draws a merged cell with
  its own style alone, so the anchor carries all four.

### 4.11 Form-control checkboxes — `MEASURED`

Measured 2026-10-04 with `unzip`, over an Excel-saved checklist with 44 checkboxes (not vendored;
`xlsx/tests/checklist.rs` rebuilds its shape):

- **Every control is spelled twice.** Once in the worksheet's `<controls>`, inside
  `<mc:AlternateContent><mc:Choice Requires="x14">` *with no `mc:Fallback`*, each `<control>`
  naming a `ctrlProp` part (`<formControlPr objectType="CheckBox" fmlaLink="$E5" …/>`) and an
  anchor. And once in the sheet's legacy VML drawing (`<legacyDrawing r:id>`), as a
  `<v:shape>` whose `<x:ClientData ObjectType="Checkbox">` holds `<x:Anchor>` (eight numbers:
  from-column, offset, from-row, offset, to-column, offset, to-row, offset; 0-based),
  `<x:FmlaLink>$E5</x:FmlaLink>`, and `<x:Checked>1</x:Checked>` only when it is ticked. A
  `DrawingML` part (`drawing1.xml`) holds a third copy of the shapes, under the same `x14`
  choice.
- The import reads the **VML**. It is the only copy outside an `x14` choice this filter does not
  satisfy (`mce.rs`), and it says everything a cell-linked checkbox is. The cell it sits in is the
  anchor's *from* corner.
- The linked cell holds the state as a boolean (`<c r="E5" t="b"><v>0</v></c>`). LibreOffice's
  conversion links each `form:checkbox` to the same cell (`doc/ods-format.md` §3.5).
- A VML shape that is not a checkbox, such as a comment's note or a button, is not read; the
  drawing part is counted as before.

### 4.12 Conditional formats — `MEASURED`

Measured 2026-10-05 by converting a hand-built workbook (four `dxf`s, five `cfRule`s; rebuilt, with a colour
scale added, by `xlsx/tests/rules.rs`) to `.fods` with LibreOffice 26.8, and by the
checklist of §4.11:

- **A rule's relative references are written from the top-left of its whole `sqref`**, not of
  the first range listed: `sqref="C3:C4 A1:A2"` with `B1>2` came back
  `is-true-formula([.B1]>2)` with `style:base-cell-address="S.A1"`, over both ranges.
- **`type="expression"`** is `is-true-formula(…)`; **`type="cellIs"`** is a comparison of the
  cell itself — `operator="between"` with two `<formula>`s became
  `cell-content-is-between(3,[.$D$2])`, `notEqual` with `"x"` became `cell-content()!="x"`.
- **`containsText`** (with its own `<formula>`, `NOT(ISERROR(SEARCH("a",D1)))`) came out as
  LibreOffice's `calcext:value="contains-text("a")"` and **no** standard `style:map`; **`top10`**
  as `top-elements(2)`, likewise. Both are `calcext:` only.
- **A `dxf` is a partial style**: only what it states is set. `<b val="0"/>` is
  `fo:font-weight="normal"`, an override and not an absence.
- **A `dxf`'s solid fill is its `bgColor`**, the opposite of a cell format's (§4.8): a
  `patternFill patternType="solid"` with `fgColor` green and `bgColor` blue drew blue, and a
  `patternFill` with **no `patternType`** and only a `bgColor` is solid in that colour.
- **A `dxf` border with one edge** came back as that edge and `none` on the other three — the
  oracle reads a `dxf`'s `<border>` as all four edges. The model's `CellStyle` has no "no border"
  distinct from "not set" (`style.rs`), so this build keeps the cell's own other edges: a
  divergence, named here.
- **Priority** is `priority`, 1 first, across the sheet. Excel applies *every* true rule, the
  higher one winning a property both set, and `stopIfTrue` cuts that short; ODF's `style:map`
  and LibreOffice draw only the first true rule (`doc/ods-format.md` §3.6, Q4, measured with
  two rules setting different properties). A workbook whose overlapping rules set different
  properties draws differently in Excel than in either ODF application.

#### Data bars — `MEASURED`

Measured 2026-12-29 by converting a hand-built workbook of nine data bars to `.fods` with LibreOffice
26.8. The attributes and their defaults are ECMA-376 §18.3.1.28 (`<dataBar>`) and, for the 2010 form,
[MS-XLSX] §2.6 (`x14:dataBar`).

- **The 2007 form**, `<cfRule type="dataBar"><dataBar><cfvo/><cfvo/><color/></dataBar></cfRule>`, has two
  `<cfvo>`s, the shortest bar's first: `min` and `max`, `num`, `percent`, `percentile` and `formula`, the
  value in `val`. It came back **without an axis** (`calcext:axis-position="none"`), from 10 to 90% of
  the cell, or as `minLength` and `maxLength` say; `showValue="0"` hides the number.
- **The 2010 form** stands in the worksheet's `<extLst>`, in `x14:conditionalFormattings`. An
  `<x14:id>` inside the 2007 rule names its `x14:cfRule`'s `id`; both describe one bar, and the second is
  the one drawn. It has the axis (`axisPosition` `automatic`, the default, `middle` or `none`),
  `gradient` (on by default), `x14:negativeFillColor`, `x14:axisColor`, and ends of `autoMin` and `autoMax`
  too, which came back as `auto-minimum` and `auto-maximum`. The value of an end is an `xm:f` element.
- **The colour is the 2007 rule's** `<color>`: the 2010 form has an `x14:fillColor` only where no 2007
  rule goes with it.
- **What the oracle leaves behind and the filter does not**: the 2010 form's `minLength` and `maxLength`
  (it kept the 2007 rule's 10 and 90), the value of an end in `xm:f` where the 2007 end is of another kind,
  and `negativeBarColorSameAsPositive`.
- **An end of the 2010 form with no `xm:f`** falls back to the 2007 rule's, as in the oracle:
  LibreOffice's own older exports write the value in an attribute, `value="10"`, that nothing reads.
- **`direction`** (right to left) has no word in ODF, and such a bar is drawn from the left.
- **A negative number's bar has the bar's own colour in the 2007 form**, which says no other. The oracle
  draws it red.

### 4.13 Underline and strikethrough — `MEASURED`

Measured 2026-10-05 by converting a workbook with one cell per `<font>` variant to `.fods` with
LibreOffice 26.8:

- `<u/>` and `<u val="singleAccounting"/>` are both `style:text-underline-style="solid"` (one
  cell style shared); the oracle does not distinguish the accounting kinds.
- `<u val="double"/>` is `style:text-underline-style="solid"` **and**
  `style:text-underline-type="double"`. The model carries the style only, so a double
  underline is drawn single and counted (`Appearance::Underline`).
- `<strike/>` is `style:text-line-through-style="solid"` with `style:text-line-through-type="single"`.
- The oracle also writes `style:text-underline-width="auto"` and
  `style:text-underline-color="font-color"`, both ODF's defaults, and `none` for both lines on
  every other cell style — which the ODF reader reads as no line at all.

### 4.14 Indent and rotation — `MEASURED`

Measured 2026-10-05 by converting one cell per `<alignment>` variant to `.fods` with LibreOffice
26.8:

- `indent="n"` is `fo:margin-left` on the paragraph properties, `n` × 0.2646cm written to three
  decimals: `0.265cm`, `0.529cm`, `0.794cm` — ten pixels at 96 dpi a step. **Not a constant of
  the oracle's**: the same conversion under loop D's own profile wrote `0.1in` a step (`0.5in`
  for five), 4% less, and the pinned image `0.1457in` (3.70mm), 40% more — the step follows the
  font the converting machine has, as a column's width does (§4.5): **three of its spaces**.
  Measured 2026-12-24 on `styles/alignment.xlsx` with its default font named: 26.2.5.2's image
  writes `0.1457in` at 11pt and `0.2646in` at 20pt (0.318 em a space, DejaVu Sans) whatever the
  font; 26.8.3.1's writes `0.2752in` for Calibri 11 and for no font stated (0.600 em, Liberation
  Mono), `0.1272in` for Arial 11 (0.278 em) and `0.1146in` for Times New Roman 11 (0.250 em).
  This filter takes the desktop's; loop D names the rest. The oracle writes the
  same left margin for right-aligned text, where Excel measures the indent from the **right**
  edge; a left margin under right-aligned text moves nothing, so this filter does not pretend
  and counts it (`Appearance::Indent`).
- `textRotation` 1–90 is `style:rotation-angle` with the same number; 91–180 turns the text
  *down* by `n - 90`, which the oracle writes as `360 - (n - 90)` (`135` → `315`).
- `textRotation="255"` is stacked letters: `style:direction="ttb"` and no angle. `CellStyle` has
  no direction, so it is counted (`Appearance::Rotation`).

### 4.15 Charts — `MEASURED`

Measured 2026-11-22 with `unzip` over a Monte Carlo retirement calculator a spreadsheet service
exported (not vendored; `xlsx/tests/charts.rs` rebuilds its shape with invented data), and against
LibreOffice 26.8.3.1's conversion of it to `.fods`:

- **Where a chart hangs.** The worksheet's `drawing` relationship names a DrawingML drawing
  (`xdr:wsDr`, namespace `http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing`);
  each `xdr:oneCellAnchor` in it holds an `xdr:graphicFrame` whose `a:graphicData` holds
  `c:chart r:id="…"`, the drawing's own relationship to the chart part (`c:chartSpace`, namespace
  `http://schemas.openxmlformats.org/drawingml/2006/chart`). The Strict spellings of both are
  `UNVERIFIED`. A drawing with no anchor at all is written for sheets without charts; it holds
  nothing.
- **Where it sits.** `xdr:from`'s `xdr:col` and `xdr:row` are 0-based (`col 1`, `row 18` is the
  oracle's frame in `B19`), `xdr:colOff`/`xdr:rowOff` are offsets into that cell and
  `xdr:ext`'s `cx`/`cy` the size, all in EMU: `6076950` × `3810000` is the oracle's 6.6453in ×
  4.1661in, 914,400 to the inch (36,000 to the millimetre) within its rounding.
- **What it is.** `c:plotArea` holds one element per chart type in drawing order, each with its
  own `c:ser`s: here `c:areaChart` with `c:grouping val="stacked"`, then `c:lineChart`. The oracle
  writes one `chart:area` chart whose area series stack (`chart:stacked`) and whose line series
  carry `chart:class="chart:line"` (`doc/chart-format.md`, Area). Both types name the same two
  `c:axId`s: one category axis (`c:catAx`) and one value axis (`c:valAx`).
- **A series.** `c:cat` and `c:val` hold a `c:strRef`/`c:numRef` whose `c:f` is a reference in
  the workbook's own formula syntax (`Rechenweg!$KL$18:$KL$78`), with an **empty** `c:numCache`
  or none at all: the values live only in the cells. `c:tx` holds the series' name either as a
  reference (`c:strRef`) or as **literal text** (`c:v`), which ODF has no attribute for; the
  oracle writes `loext:label-string="&quot;Basis&quot;"`, quotes included.
- **Colour.** `c:spPr`'s `a:solidFill/a:srgbClr val="000000"` with `a:alpha val="30000"` is the
  oracle's `draw:fill-color="#000000" draw:opacity="30%"`: `a:alpha` is thousandths of a percent.
  A line's colour is its `a:ln`'s fill.
- **Axes and legend.** `c:legendPos val="b"` is `chart:legend-position="bottom"`. A
  `c:majorGridlines` is the axis' `chart:grid chart:class="major"`; a `c:title` whose text is
  empty is no title at all, and one reading `pro Monat` is that axis' title. `c:delete val="0"`
  with `c:tickLblPos val="nextTo"` shows the tick labels.
- **The value axis' scale.** `c:scaling`'s `c:min` and `c:max` are `chart:minimum` and
  `chart:maximum`, and `c:logBase` is `chart:logarithmic="true"` whatever its base: ODF has one kind
  of logarithmic axis. Measured with LibreOffice 26.2.5.2 in both directions, bases 2 and 10.
  `c:orientation val="maxMin"` is `chart:reverse-direction`, not read on a value axis.
- **The other kinds and anchors**, measured the same day by converting hand-built workbooks (one
  chart each, two series of `Data!A1:C4`, no theme part): `c:barChart` with `c:barDir val="col"`
  is `chart:bar`, and with `val="bar"` the same plus `chart:vertical="true"`, bars lying down;
  `c:grouping val="stacked"` on it is `chart:stacked`, `val="percentStacked"` on an area chart
  `chart:percentage`; `c:lineChart` is `chart:line`, `c:pieChart` `chart:circle`,
  `c:doughnutChart` `chart:ring` and `c:scatterChart` `chart:scatter`. `c:legendPos` `r`, `t`,
  `l` and `tr` are `end`, `top`, `start` and `end`, and no `c:legend` is no legend. A chart's
  `c:title` with rich text is its `chart:title`. An `xdr:twoCellAnchor` from `E2` to `K17` is
  6 columns × 15 rows the oracle sizes at 4.0161in × 2.6661in: a column no `<col>` sizes is Excel's
  64 pixels, and a row no `<row ht>` sizes is the oracle's own 0.452cm. An `a:schemeClr` with no
  theme part is the oracle's default colour.
- **Theme colours**, measured the same day with the Office theme's scheme in the workbook:
  `a:schemeClr val="accent1"` is the scheme's `#4472c4`, `tx1`/`bg1`/`tx2`/`bg2` are
  `dk1`/`lt1`/`dk2`/`lt2`; `a:lumMod` and `a:lumOff` (thousandths of a percent) multiply and then
  offset the colour's HSL lightness — `accent2` at 75% is `#c55a11`, `accent6` at 60% + 40%
  `#a9d18e`, `tx1` at 50% + 50% `#808080`, exactly; `a:alpha` 50% is `draw:opacity="50%"`.
  `a:shade` and `a:tint` 50% on `accent1` gave `#325490` and `#c0c8e3`, which no blend in sRGB or
  linear light reproduces to the unit, so they are `UNVERIFIED` and not read.
- **3D kinds:** `c:pie3DChart`, `c:bar3DChart`, `c:line3DChart` and `c:area3DChart` are read as
  their flat kind and drawn flat — the same numbers without the depth; two of the eleven chart
  parts in LibreOffice's own xlsx test files are 3D pies. A 3D chart with a series axis
  (`c:serAx`) is still dropped.
- **Read past:** `c:manualLayout`, fonts and text colours (`c:txPr`), `c:smooth` (the oracle's
  `chart:interpolation="cubic-spline"`), `c:marker`, a value axis' `c:min` and number format, and
  line widths and dashes. The import draws a smoothed line straight and a dashed one solid.

### 4.16 Frozen panes — `MEASURED`

Measured 2026-12-01 (LibreOffice 26.8.3) by giving a one-sheet workbook each `<pane>` below and
converting it to `.xlsx` again with `soffice --convert-to xlsx`, which writes the pane it read:

| `<pane>` in `<sheetView>` | Comes back as |
|---|---|
| `xSplit="1" state="frozen"` | the same, `ySplit="0"` added: one column frozen |
| `xSplit="2" ySplit="1" state="frozenSplit"` | `state="frozen"`: two columns and one row frozen |
| `xSplit="2400" ySplit="1200" state="split"` | `state="split"`, the positions rescaled: a movable split, not a freeze |
| `xSplit="1" ySplit="2"`, no `state` | no pane at all |

So a freeze is `state` `frozen` or `frozenSplit`, and then `xSplit` counts columns and `ySplit`
rows — the counts `doc/ods-format.md` §3.7 writes as `HorizontalSplitPosition` and
`VerticalSplitPosition`. A `split` pane is measured in twentieths of a point and has no home in
the model; it stays counted as `Appearance::Pane`.

### 4.17 Comments — `MEASURED`

Measured 2026-12-25 (LibreOffice 26.8.3.1) with `soffice --convert-to fods`, over
`xlsx/tests/data/corpus/document/comments.xlsx` and workbooks built by hand with one case per cell.
They say what the oracle does; no file here was saved by Excel. `doc/ods-format.md` §3.9 is the ODF
side.

**Where they are.** The worksheet's relationship of type `…/relationships/comments` names a part
(`xl/comments1.xml`) with an `<authors>` list and a `<commentList>`: one `<comment ref="B2"
authorId="1">` per cell, `authorId` counting `<author>`s from 0, and its text in `<text>`, as a `<t>`
or as `<r><t>` runs. The cell needs no `<c>` of its own. The part has no date.

| In the part | The oracle's comment |
|---|---|
| a newline in `<t>`, `_x000D_` before it included | a new `text:p` |
| several runs | one text; the first run's formatting is the whole comment's |
| `<rPh>` | left out |
| `xml:space="preserve"` spaces | kept |
| a first bold run `Ada:` naming the author | text like any other, kept |
| an empty `<author>`, or an `authorId` past the list | the author `Unknown Author`, words of the oracle's own |
| an empty `<text/>` | a comment with one empty paragraph, which §3.9 loses at the next save |
| two comments with one `ref` | the second |
| the date | none: an empty `meta:date-string`, valid, which a second pass replaces with the moment it ran |

**Whether one is shown** is in the sheet's VML drawing (`<legacyDrawing r:id>`), in the `<v:shape>`
whose `<x:ClientData ObjectType="Note">` has the cell's 0-based `<x:Row>` and `<x:Column>`. The oracle
goes by the shape's style alone:

| `style` | `<x:Visible/>` | The oracle shows it |
|---|---|---|
| `visibility:hidden` | either | no |
| `visibility:visible` | either | yes |
| no `visibility` | either | yes |
| no shape for the cell, or no VML at all | | yes |

Which of the two Excel goes by, and what it does with a comment that has no shape, is `UNVERIFIED`.

**Threaded comments** are parts of their own beside that one: `xl/threadedComments/threadedComment1.xml`
(from the worksheet, relationship type
`http://schemas.microsoft.com/office/2017/10/relationships/threadedComment`) with a
`<threadedComment ref dT personId id>` per text, a reply having a `parentId`, and
`xl/persons/person.xml` (from the workbook, type `…/relationships/person`) with the names. The oracle
takes the author from the person's `displayName` and keeps the thread in `loext:` elements. The
comment's own text stays what `comments1.xml` says, which is **a stand-in and not the first text of
the thread**, and its `dT` does not become the comment's date. The wording of Excel's stand-in is
`UNVERIFIED`, so it may not be taken apart: the first text is the `<threadedComment>` without a
`parentId`.

### 4.18 Links — `MEASURED`

Measured 2026-12-25 (LibreOffice 26.8.3.1) with `soffice --convert-to fods` over a workbook built by
hand, one case per cell, and by exporting the cases of `doc/ods-format.md` §3.10, which is the ODF
side. No file here was saved by Excel.

**Where they are.** `<hyperlinks>` in the worksheet, a `<hyperlink ref="B2">` per cell or range. The
address is in the worksheet's relationships, by `r:id` (type `…/relationships/hyperlink`,
`TargetMode="External"`); a place in the workbook is in `location` instead, without a `#`; with
both, the place is in the file the address names.

| In the workbook | The oracle's cell |
|---|---|
| a text cell | the whole text is the link |
| `ref="B21:C21"` | a link on each cell |
| **a number, a formula, a boolean, an error, an empty cell** | **no link**; the cell's look and value stay |
| `display` | not read: the cell's own text is the link's |
| `tooltip` | dropped |
| `location="'My Data'!B2"`, `"One!$C$3"`, `"C3"`, `"total"` | `#'My Data'.B2`, `#One.$C$3`, `#C3`, `#total` |
| `r:id` and `location` | `other.xlsx#Sheet9!A1`: the place as it was written |
| an `r:id` with no relationship, or neither | plain text |

### 4.19 Data validation — `MEASURED`

Measured 2026-12-25 as §4.18 was. `doc/ods-format.md` §3.11 has the ODF spelling of each.

`<dataValidations>` has a `<dataValidation>` per rule, `sqref` naming its cells: several ranges with
spaces between. `<formula1>` and `<formula2>` are formulas in the workbook's own spelling, relative
references written for the first cell of `sqref`.

| `type`, with `operator` | The oracle's condition |
|---|---|
| `whole`, `decimal`, `date`, `time` | `cell-content-is-whole-number()`, `…-decimal-number()`, `…-date()`, `…-time()`, `and` the comparison |
| no `operator`, `between`; `notBetween` | `cell-content-is-between(f1,f2)`; `cell-content-is-not-between(f1,f2)` |
| `equal`, `notEqual`, `lessThan`, `lessThanOrEqual`, `greaterThan`, `greaterThanOrEqual` | `cell-content()=f1`, `!=`, `<`, `<=`, `>`, `>=` |
| `textLength` | `cell-content-text-length()=5`, `cell-content-text-length-is-between(2,5)` |
| `list` with `"red,green"` | `cell-content-is-in-list("red";"green")`: spaces before an entry go, those after it stay, and a number is in quotes too (`"1,2.5"` is `"1";"2.5"`) |
| `list` with a range or a name | `cell-content-is-in-list([.$D$1:.$D$3])`, `…(choices)` |
| `custom` | `is-true-formula(f1)` |
| `none`, or no `type` | no condition, its messages kept |

A date or a time is its serial number (`46023`, `0.5`). `allowBlank="1"` is
`table:allow-empty-cell="true"`, and missing is `false`. **`showDropDown="1"` hides the list's
button** (`table:display-list="no"`, which is invalid ODF: `doc/ods-format.md` §3.11), the reverse
of its name. `showErrorMessage` and
`showInputMessage` say whether each message is shown: with neither, the rule stays and refuses
nothing. `errorStyle` is `stop` when missing, `warning` or `information`; `errorTitle`, `error`,
`promptTitle` and `prompt` are the messages' titles and texts.

**A second list** (measured 2026-12-26) holds the rules whose formulas name another sheet, where
Excel 2010 and later write them: `<x14:dataValidations>` in the worksheet's `<extLst>`, with an
`<x14:dataValidation>` per rule. The attributes are the same but for `sqref`, which is an element,
`<xm:sqref>D2:D9 E4</xm:sqref>`, and the formulas are one deeper:
`<x14:formula1><xm:f>Lists!$A$1:$A$3</xm:f></x14:formula1>`. The oracle reads both lists alike.
An entry of a literal list with nothing in it (`"a,,b, "`) is an empty one: `"a";"";"b";""`.

## 5. Functions whose semantics differ under the same name

`doc/xlsx-import.md` Part II §3 takes the decision: the importer translates a function by its
**name** — the name that means the same function in ODF, measured below — and never rewrites a
call. This section is the list of where that matters.

Known candidates under one name in both, all `UNVERIFIED` until each is run against the oracle:
`MOD` with operands of opposite sign, `ROUND`'s tie rule, and the error produced by `x^y` for a
negative `x` and a fractional `y`. Loop E's machinery already generates and compares exactly
this shape of case, and is the cheap way to build the list. `MOD`, `ROUND`, `INT` and `TRUNC`
are implemented, and are where a divergence would bite.

`CEILING` and `FLOOR` were on that list and are not any more: they are two names, §5.1.

### 5.1 The names the oracle's import gives Excel's functions — `MEASURED` (2026-10-18, LibreOffice 26.8.1.1)

Method: a workbook with one call per cell, every function Excel has — 289 unprefixed and 231
written as `_xlfn.` — each with one argument and then, for the ones that came back lowercased,
again with a plausible argument list; converted with `soffice --headless --convert-to fods`
and the `table:formula` of each cell read back. A name the oracle's import does not know comes
back **lowercased with its marker** (`_xlfn.iso.ceiling`), and evaluates to `#NAME?` there.

| Excel writes | The oracle writes | Which |
|---|---|---|
| `CEILING`, `FLOOR` | `COM.MICROSOFT.CEILING`, `COM.MICROSOFT.FLOOR` | the only two unprefixed names given Microsoft's prefix: Excel's are not §6.17's. Measured against the oracle's own functions of those names: `(-2.5;2)` is -2 and -4, `(-2.5;-2)` is -4 and -2, a positive N with a negative Significance is `Err:502`, `FLOOR(2.5;0)` is `Err:502` and `CEILING(2.5;0)` 0 — the multiple of `N/Significance` stepped on the number line, as Excel's documentation describes |
| `CHIDIST`, `CHIINV`, `CHITEST`, `FDIST`, `FINV`, `NORMSDIST`, `NORMSINV`, `TDIST` | `LEGACY.` + the name | ODF's prefix for the pre-2010 distributions; `TINV`, `BETADIST` and the rest keep their names |
| `_xlfn.F.DIST`, `_xlfn.F.INV`, `_xlfn.SKEW.P`, `_xlfn.FORMULATEXT` | `FDIST`, `FINV`, `SKEWP`, `FORMULA` | Excel 2010's names for what ODF already had |
| `_xlfn.IFNA`, `ISOWEEKNUM`, `DAYS`, `XOR`, `COT`, `NUMBERVALUE`, `UNICHAR`, `SHEET`, `GAMMA`, `PHI`, `RRI`, `PDURATION`, … | the name, marker stripped | ODF has them under Excel's name |
| `_xlfn.AGGREGATE`, `CEILING.MATH`, `CONCAT`, `IFS`, `MAXIFS`, `MINIFS`, `STDEV.S`, `SWITCH`, `TEXTJOIN`, `XLOOKUP`, `XMATCH`, `LET`, the dotted statistics, the dynamic-array functions, … (`xlsx/src/formula.rs`'s `MICROSOFT`) | `COM.MICROSOFT.` + the name | Excel's own functions, which ODF does not have |
| `_xlfn._xlws.SORT`, `_xlfn._xlws.FILTER` | `COM.MICROSOFT.SORT`, `COM.MICROSOFT.FILTER` | Excel's spelling for worksheet-only functions; with `_xlfn.` alone the oracle does not recognise them |
| `_xlfn.ARRAYTOTEXT`, `BYCOL`, `BYROW`, `ISO.CEILING`, `ISOMITTED`, `LAMBDA`, `MAKEARRAY`, `MAP`, `NETWORKDAYS.INTL`, `REDUCE`, `SCAN`, `WORKDAY.INTL`, `BAHTTEXT` | lowercased, marker kept | names the oracle's *import* does not know, though its own documents carry every one as `COM.MICROSOFT.` + the name (`sc/qa`) — which is what this filter writes, since that is the name an ODF reader looks for |
| `_xlfn.BINOM.DIST.RANGE`, `ECMA.CEILING`, `IMCOSH`, `IMCOT`, `IMCSC`, `IMCSCH`, `IMSEC`, `IMSECH`, `IMSINH`, `IMTAN`, `IMAGE`, `REGEXEXTRACT`, `REGEXREPLACE`, `REGEXTEST`, `VALUETOTEXT`, `GROUPBY`, `PIVOTBY`, `PERCENTOF`, `TRIMRANGE` | lowercased, marker kept | unknown to the oracle in either direction; this filter strips the marker and carries the name, which is nobody's |
| the cube functions, `CALL`, `REGISTER.ID`, `RTD`, `PHONETIC`, `USDOLLAR` | lowercased | not functions anywhere in ODF |

## 6. Where facts come from

- ECMA-376 / ISO-IEC 29500, cited by part and section. Not vendored here: unlike the OASIS
  ODF specs in `doc/`, it is not redistributed with this repository.
- The pinned oracle (`ci/libreoffice-image`, via `scripts/soffice-docker/soffice`), for
  anything the spec leaves room in. Every measurement records the command and the date.
- LibreOffice's `sc/source/filter/oox/`, read and cited by `file:line`, never copied — and
  only after the specification has been consulted first.

---

## 7. The document level

### 7.1 Sheet names LibreOffice will not keep — `MEASURED`

`document/sheets.xlsx` carries `Has[Brackets]` and `Has/Slash`. The pinned oracle (26.2.5.2)
**drops both sheets, cells and all** (loop D, 2026-09-19); LibreOffice 26.8.0.3 keeps them as
`Sheet9` and `Sheet10`, cells included (2026-09-21), and so does the image's 26.8.3.1
(2026-12-24). Neither keeps the name. This model can
address both when quoted — `=['Has/Slash'.A1]+1` evaluates, measured with `grind sheet set` —
so the restriction is LibreOffice's, not ODF's: the schema types `table:name` as a `string`.
This filter renames them by the corpus's own suggestion (each of `[ ] * ? : / \` to `_`, and an
apostrophe at either end), and the character list is the manifest's, `SPEC` for LibreOffice's
behaviour rather than read out of its source.

What 26.8.3.1 does, measured 2026-12-24 with three hand-made workbooks converted to `.fods` in
both images: a name holding any of `[ ] * ? : / \`, or an apostrophe at either end, becomes
`Sheet<n>`, where `n` is the sheet's place in the workbook, or the next number no sheet has taken
(`x/y` third after `Sheet3` and `Sheet4` is `Sheet5`; a refused **first** sheet is `Sheet2`). The
cells stay. A formula in another sheet does not follow the rename: `='last/one'!A1*2` is written
`of:='last/one'!a1*2`, which reads as nothing. 26.2.5.2 writes the same broken formula and keeps
the cells only of a refused first sheet, as `Sheet1`. So a workbook with such a name still loses
something in either, and the rename here stands.

### 7.2 Protection that locks nothing — `MEASURED`

LibreOffice's own `.xlsx` export writes `<workbookProtection/>` with no attributes
(`xlsx/tests/data/sample.xlsx`, read 2026-09-21). ECMA-376 §18.2.29 defaults every lock
(`lockStructure`, `lockWindows`, `lockRevision`) to false, and §18.3.1.85 defaults
`<sheetProtection sheet>` to false, so neither element protects anything unless a lock is set.
Only a set lock is counted as `Dropped::Protection`.

### 7.3 Page setup the oracle's own default already prints — `MEASURED`

A spreadsheet document with no page style of its own prints, in the oracle, the sheet's name
centred as its header and `Page N` centred as its footer (`grind sheet import
xlsx/tests/data/sample.xlsx`, then `soffice --convert-to pdf` in the pinned image, LibreOffice
26.2, 2026-11-15). LibreOffice's `.xlsx` export writes exactly that on every sheet:
`<oddHeader>&amp;C&amp;"Times New Roman,Regular"&amp;12&amp;A</oddHeader>` and
`<oddFooter>&amp;C&amp;"Times New Roman,Regular"&amp;12Page &amp;P</oddFooter>` (the same file).
Read with the font codes (`&"…"`, ECMA-376 §18.3.1.39) and size codes (`&` and digits) left out,
those two are the default the import already produces, and are not counted; any other header or
footer text is `Dropped::PageSetup`. So are a landscape page, a scale other than 100,
`fitToPage`, a manual break, and a print area or titles. `<pageMargins>` alone is not: every
producer writes it.

### 7.4 Filtered rows — `SPEC`

Excel writes `hidden="1"` on every row an autofilter excludes (§18.3.1.73 does not distinguish
the reason), so a row hidden by the filter and a row hidden by hand are one spelling. This
filter gives a row to the carried filter when the filter hides it, and keeps it hidden by hand
otherwise — which is right unless a row was both, a case the file cannot express either.

### 7.5 A comma at the top of a defined name — `SPEC`

In a `<definedName>` a top-level `,` is the union operator (`Data!$A$1:$A$2,Data!$B$4:$B$5`,
`document/defined-names.xlsx`'s `Multi_Area`); in a cell's formula a comma only ever separates
arguments. The expression is parenthesised before it is translated, which makes it the same
union inside parentheses a cell may hold: OpenFormula's `~`.
