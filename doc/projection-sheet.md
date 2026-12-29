<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The projection's grammar — `grind sheet`

> **1:1 with the subset this build supports — and the subset is still evolving.**
> — `doc/dsl.md` §3.7

`doc/dsl.md` §3.7 names the engineering problem this file exists to solve: *a hand-written
grammar is a second scope line, and two scope lines diverge.* The projection is bijective or it
is a prettier `.csv`, and a bijection that nobody checks decays the first time the model grows
a field.

So the grammar is not prose. `sheet/tests/projection_scope.rs` reads this document and fails
the build when it and the code disagree, four ways:

1. **Every node here is one the writer emits.** Extracted from `sheet/src/projection/write.rs`,
   both directions — a node documented and never written is a promise, and a node written and
   never documented is the drift this file exists to catch.
2. **Every example here parses.** The `Example` column is a complete projection body; the test
   puts a `grind spreadsheet` header on it and reads it. An example that stops parsing is a
   grammar change nobody wrote down.
3. **Every example still holds its node after a round trip.** Read the example, project the
   model it produced, and the node has to be in the output. This is what separates *accepted*
   from *carried*: a node the reader parses and then throws away would pass (2) and fails here.
4. **Every field of the model is accounted for** — see *The state* below. A new side table on
   `Sheet` fails the build until it has a node or a named gap, which is the check that would
   have caught charts.

One per application, like `doc/cli-parity-sheet.md` and for the same reason (**R9**): a
`doc/projection-text.md` arrives with D2 rather than a second section here, because two
applications sharing one document would pass every check while covering half as much.

## The nodes

`Carries` is the model state the node is the spelling of. `Example` is a complete projection
body — one or more document-level nodes — and it is executable, not illustrative.

| Node | Carries | Example |
|---|---|---|
| `sheet` | `Document::sheets`, `Sheet::name` as its argument, `Sheet::hidden` as `hidden=#true`, and `Sheet::frozen` as `frozen-rows=` and `frozen-cols=`, each omitted at 0 | `sheet Sales frozen-rows=1 { }` |
| `null-date` | `Document::null_date`, as `YYYY-MM-DD`. Omitted at its default, which is why the example is the *other* epoch a real document uses | `null-date "1904-01-01"` |
| `null-year` | `Document::null_year`. Omitted at its default | `null-year 1919` |
| `locale` | `Document::locale` — how the document spells its numbers, as a language and optionally a country (`doc/ods-format.md` §5.2). Omitted when the document states none | `locale "de-DE"` |
| `font-size` | `Document::default_font_size` — what a cell naming no size is set in (`doc/ods-format.md` §5.2). Omitted at 10pt | `font-size "11pt"` |
| `name` | one entry of `Document::names` — §5.11's `table:named-expressions` | `name "tax_rate" "[$Sales.$B$1]"` |
| `col` | `Sheet::col_widths` and `Sheet::hidden_cols` for one column, numbered from 1 | `sheet S { col 2 width="2.258cm" hidden=#true }` |
| `row` | two things by position: `Sheet::row_heights` and `Sheet::manually_hidden_rows` at the sheet level — `measured=#true` when the height measures the row's content, which may outgrow it (`Sheet::row_measured`) — and one line of a grid inside an `at` | `sheet S { row 3 height="0.45cm" hidden=#true; at A1 { row Region 4200 #null } }` |
| `at` | where a grid of plain values starts. Its rows carry `Sheet`'s cell values; `#null` is a hole | `sheet S { at B2 { row 4200 4800 } }` |
| `cell` | one cell that carries more than a value — `Sheet::formulas`, `Sheet::kinds`, and the value beside them | `sheet S { cell B5 15400 formula="of:=SUM([.B2:.B4])"; cell A7 45123 date=#true; cell A8 0.5 time=#true }` |
| `style` | one entry of `Sheet::styles`, over every cell of its range | `sheet S { style B1:C1 bold=#true italic=#true size="12pt" color="#ff4136" background=navy align=center valign=middle wrap=#true underline=#true strike=#true indent="0.265cm" rotate="45" border="0.5pt solid #000000" }` |
| `format` | one entry of `Sheet::formats`, over every cell of its range. Compact when `numfmt::preset` builds it, a block of parts when it does not — with `elapsed=#true` on a time that counts past a day | `sheet S { format B2:C5 currency decimals=2 grouping=#true symbol="EUR" locale="de-DE"; format D1 datetime; format D2 duration; format D3 fraction; format E1 number decimals=1 color="#ff0000" }` |
| `fraction` | one `Part::Fraction` inside a `format`: `up-to=` the largest denominator or `of=` the only one, `min-int=` the whole part's digits (absent for `7/2`), and the digits `min-numerator=` and `min-denominator=` keep blank | `sheet S { format A1 number { fraction of=16 min-int=0 min-numerator=2; text " in" } }` |
| `merge` | one entry of `Sheet::merges` — a merged range, written as the range it takes in. Its top-left cell holds the value; no two may overlap | `sheet S { at B2 { row Heading }; merge B2:D2 }` |
| `array` | one entry of `Sheet::matrices` — an array formula, written as the range its result fills. Its top-left cell holds the formula and every cell an element of the result; no two may overlap | `sheet S { cell C1 10 formula="of:=[.A1:.A2]*2"; cell C2 20; array C1:C2 }` |
| `checkbox` | one entry of `Sheet::checkboxes` — a checkbox drawn in a cell, `link=` the cell whose value it shows and sets (with its sheet only when that is another), or `checked=` for its own state when it is linked to nothing (`doc/ods-format.md` §3.5) | `sheet S { checkbox B5 link=E5 name="Check Box 1"; checkbox B6 checked=#true label="Done" }` |
| `comment` | one entry of `Sheet::comments` — a comment on a cell (`doc/ods-format.md` §3.9): what it says, a line per paragraph, `author=` and `date=` (a date and time) when it has them, and `shown=#true` when it stays open on the sheet | `sheet S { comment B5 "Check with Ana" author="Ana" date="2026-03-04T09:30:00"; comment B6 "Two\nlines" shown=#true }` |
| `link` | one link of `Sheet::links` — on a text cell's text (`doc/ods-format.md` §3.10): the cell, where it goes, and `from=` and `to=`, the first and last of the characters it is on, counted from 1, when that is not all of them. Refused past the end of the text, over another link, and on a cell that is not text | `sheet S { cell B7 "see the site"; link B7 "https://example.org/" from=5 to=12; cell B8 "Data"; link B8 "#Data.A1" }` |
| `rule` | one entry of `Sheet::rules`, in priority order — a conditional-format rule (`doc/conditional-format.md`): its ranges as words, `when=` the condition in ODF syntax written from the first range's top-left cell (or from `base=` when it is another), and the style it draws in `style`'s own properties | `sheet S { rule B5:D9 B12:D14 when="[.$E5]=TRUE()" background="#97e8ca"; rule A1 when="[.A1]<0" base=A1 color="#ff0000" bold=#true }` |
| `data-bar` | one entry of `Sheet::bars`, the first on a cell first — bars behind a range's numbers (`doc/ods-format.md` §3.6): its ranges as words, `color=`, and what differs from a new bar: `negative=` the colour of a negative number's, `axis=` `middle` or `none`, `axis-color=`, `from=` and `to=` what the shortest and the longest bar stand for (`smallest` or `largest`, a number, `"10%"`, `"percentile 10"` or `"=[.C1]"`), `shortest=` and `longest=` their lengths in percent of the cell, `gradient=#false`, `value=#false` for no number | `sheet S { data-bar C2:C12 color="#3366cc"; data-bar D2:D12 F2:F12 color="#118844" negative="#aa5500" axis=none axis-color="#777777" from="10%" to="=[.C1]" shortest=10 longest=90 gradient=#false value=#false }` |
| `validation` | one entry of `Sheet::validations` — what may be typed into the cells of its ranges (`doc/ods-format.md` §3.11): the ranges as words, `when=` the condition in ODF's own words, written from the first range's top-left cell (or from `base=`), a list as a `one-of` child instead, `empty=#false` where an empty cell is not accepted, `list=sorted` or `list=hidden`; with neither a condition nor a list it accepts anything | `sheet S { validation A2:A20 { one-of red green 2.5 }; validation B2 B4:B9 when="cell-content-is-whole-number() and cell-content-is-between(1,5)" empty=#false; validation C2 list=sorted when="cell-content-is-in-list([.$F$1:.$F$3])" }` |
| `one-of` | under `validation`: a list's entries, each as somebody would type it | `sheet S { validation A2:A20 { one-of red green } }` |
| `help` | under `validation`: what is said while such a cell is selected; `title=`, and `shown=#false` for one that is kept and not shown | `sheet S { validation A2 { one-of red; help "Pick a colour" title=Colour } }` |
| `error` | under `validation`: what is said to anything else, refused unless `kind=warning` or `kind=information`; without the node it is refused in grind's words, and with `shown=#false` nothing is refused | `sheet S { validation A2 { one-of red; error "Only red" title=Colour kind=warning }; validation B2 { one-of red; error shown=#false } }` |
| `filter` | `Sheet::filter` — §9.4's `table:database-range` | `sheet S { filter "__Anonymous_Sheet_DB__0" A1:C4 header=#true buttons=#true }` |
| `keep` | one field of `Filter::keep`: the values that field keeps | `sheet S { filter "f" A1:C4 { keep 0 North South } }` |
| `when` | one field of `Filter::when`: an operator and a number, once or more, all of which hold; a date is its serial number | `sheet S { filter "f" A1:C4 { when 1 ">" 1000 "<" 5000 } }` |
| `map` | one `numfmt::Map` — a `style:map` branch, its comparison, its operand and its own format, with `color=` the colour that branch draws in (a red negative's red) | `sheet S { format A1 number { text "-"; number decimals=2; map ">=" "0" number color="#0000ff" { number decimals=2 } } }` |

### What a line may cover

Every address is a place on the sheet, `A1` to `XFD1048576`, whichever node it is on; past it the line
is an error. A `style` or a `format` covers at most 65,536 cells
([`MAX_LINE_CELLS`](../sheet/src/projection/mod.rs)), and all of them in one file at most 4,000,000, what the ODF reader lays out from one file. Each such cell is
stored by itself, and a file is read again while somebody types in it: without a limit, `A1:C1048576`
on the way to `A1:C10` took the machine's memory. The writer splits a larger block into several lines.

### A formula does not need its answer

**The cached value is optional, and leaving it out is the point.** `cell B5 "=SUM([.B2:.B4])"`
is a whole cell: the reader takes a bare `=…` in the value position as the formula, and the
cached value stays empty. So a model can be written by hand without doing any of its arithmetic,
which is most of why a person would write one by hand at all.

```kdl
sheet Budget {
    at A1 {
        row Rent      1800
        row Food      520
    }
    cell B3 "=SUM([.B1:.B2])"    // no answer, and none needed
}
```

`grind sheet recalc` fills them in, and R6's splice makes that one line of diff per cell — the
comments and the alignment are untouched, so a hand-written model stays hand-written after its
first recalculation.

**ODF's side of it is a real difference and not a formality.** `doc/ods-format.md` §4: a formula
written without a cached value is schema-legal and renders **blank** in LibreOffice until
something recalculates it. So `grind convert model.grind model.fods` gives a file that opens
empty, and `grind sheet recalc` is the step that makes it show anything. The CLI says so — the
staleness warning on every write is exactly this — and `fizzbuzz.fods` in `sheet/tests/data/kb/`
is a document LibreOffice itself wrote that way.

That file is also what this cost to get right: a formula with no cached value used to be outside
`Sheet::used_rows`, which is the rectangle `odf::write` emits, so **regenerating fizzbuzz wrote a
sheet with no rows in it** — eighteen formulas in, zero out. `sheet/tests/kb.rs` pins it now.

### The parts of a number format

`numfmt::Format` is an ordered sequence of `Part`s and not a format string, deliberately
(`doc/ods-format.md` §5.2), so the projection spells the parts rather than inventing Excel's
`#,##0.00`. One node per `number:*` element, named as that element is minus its prefix.

Each example below is deliberately **not** one of `numfmt::preset`'s, because a preset is
written in the compact form and its parts would not appear at all — which is check (3) above
doing its job while this table was being written.

| Node | Carries | Example |
|---|---|---|
| `text` | `Part::Text` — `number:text`, a literal separator or unit | `sheet S { format A1 number { text " €" } }` |
| `number` | `Part::Number` — `number:number` and its four attributes | `sheet S { format A1 number { number decimals=2 min-decimals=1 min-int=1 } }` |
| `embedded` | one of `Part::Number`'s `embedded` — `number:embedded-text`, its position (whole digits to its right; negative reaches into the decimals) and its text | `sheet S { format A1 number { number min-int=10 { embedded 4 "-"; embedded 7 ") " } } }` |
| `scientific` | `Part::Scientific` — `number:scientific-number`: its decimals, minimum integer and exponent digits, the exponent's interval, and whether a positive exponent shows its plus | `sheet S { format A1 number { scientific decimals=2 min-decimals=2 min-int=1 min-exp=2 interval=3 plus=#false } }` |
| `currency` | `Part::Currency` — `number:currency-symbol`, the symbol as its argument | `sheet S { format A1 currency { currency "EUR" } }` |
| `year` | `Part::Year` — `number:year`, `long` being four digits | `sheet S { format A1 date { year long=#true } }` |
| `month` | `Part::Month` — `number:month`; `textual` is a name rather than a number | `sheet S { format A1 date { month long=#true textual=#true } }` |
| `day` | `Part::Day` — `number:day` | `sheet S { format A1 date { day long=#true } }` |
| `day-of-week` | `Part::DayOfWeek` — `number:day-of-week` | `sheet S { format A1 date { day-of-week long=#true } }` |
| `hours` | `Part::Hours` — `number:hours` | `sheet S { format A1 time { hours long=#true } }` |
| `minutes` | `Part::Minutes` — `number:minutes` | `sheet S { format A1 time { minutes long=#true } }` |
| `seconds` | `Part::Seconds` — `number:seconds`, with sub-second decimals | `sheet S { format A1 time { seconds long=#true decimals=2 } }` |
| `am-pm` | `Part::AmPm` — `number:am-pm`, whose presence is what makes the hours a 12-hour clock | `sheet S { format A1 time { am-pm; hours } }` |
| `boolean` | `Part::Boolean` — `number:boolean` | `sheet S { format A1 boolean { text "= "; boolean } }` |
| `content` | `Part::Content` — `number:text-content`, where the string goes in a text style | `sheet S { format A1 text { text ">"; content } }` |

## The state

Every field of `grind_sheet::model::Document` and `grind_sheet::model::Sheet`, and the node
that carries it — or `gap:` and the reason there is none. Read out of `sheet/src/model.rs` at
compile time, so a field added there fails the build until it appears here.

This is the sheet's answer to §3.7's *"an element that enters the scope line without a
projection node fails the build"*. A spreadsheet has no element scope line the way
`doc/text-core.md` is one for text — what it has is a model, and the model's fields are the
thing that grows.

| Field | Node |
|---|---|
| `Document::sheets` | `sheet` |
| `Document::names` | `name` |
| `Document::name_spellings` | `name` (its first argument, as spelled) |
| `Document::null_date` | `null-date` |
| `Document::null_year` | `null-year` |
| `Document::locale` | `locale` |
| `Document::default_font_size` | `font-size` |
| `Document::meta` | gap: the properties set since the read, applied to the file a save writes (`doc/metadata.md`). The properties themselves live in `office:meta`, which no projection carries |
| `Document::page_styles` | gap: what the file's page styles say (`doc/ods-format.md` §3.8), read to print with and never written. A projection has no page style, so what is made from one prints on the built-in one |
| `Document::source` | gap: R6's retained bytes of the form the document was *read* from. Not state a document has — a physical form does — and a projection is a third form, which D5 gave a splice of its own |
| `Document::projection_source` | gap: **that splice** — the projection's own retained text and the byte range of every cell in it. The same argument one row up, and the reason it is a second field rather than a variant of the first is that the two retain different things (`grind_core::projection::source`) |
| `Document::cut_short` | gap: that the file read ended in the middle, which is a fact about that file; what is projected is the part that was read |
| `Document::edits` | gap: what has changed since the read, which is a fact about a session rather than about a document |
| `Sheet::name` | `sheet` |
| `Sheet::hidden` | `sheet` (its hidden property) |
| `Sheet::frozen` | `sheet` (its frozen-rows and frozen-cols properties) |
| `Sheet::cols` | `at` and `cell` — the column store is the cell values, and those are what a grid row and a `cell` node hold |
| `Sheet::formulas` | `cell` |
| `Sheet::kinds` | `cell` |
| `Sheet::formats` | `format` |
| `Sheet::styles` | `style` |
| `Sheet::col_widths` | `col` |
| `Sheet::row_heights` | `row` |
| `Sheet::measured_rows` | `row` (its measured property) |
| `Sheet::hidden_cols` | `col` |
| `Sheet::manually_hidden_rows` | `row` |
| `Sheet::filter` | `filter` (all but a condition grind does not read, which has nothing to spell) |
| `Sheet::merges` | `merge` |
| `Sheet::matrices` | `array` |
| `Sheet::checkboxes` | `checkbox` |
| `Sheet::comments` | `comment` |
| `Sheet::links` | `link` |
| `Sheet::rules` | `rule` |
| `Sheet::bars` | `data-bar` |
| `Sheet::validations` | `validation` |
| `Sheet::print` | gap: print ranges, repeated rows and page breaks belong with the page style they print on, which a projection does not have either |
| `Sheet::origin` | gap: which `table:table` of the file the sheet was read from — R6's bookkeeping for a regenerating save, equal across every sheet and never written. The same argument as `Document::source` |
| `Sheet::charts` | gap: `doc/dsl.md` §3.8 — expressible, verbose, and nobody hand-writes one, so charts go in for bijectivity rather than for authoring and are not in yet. Loop F excludes them **by name**, and `charts_are_the_one_named_gap` fails the day they stop being a gap |

## What this document is not

It is not the *design* — `doc/dsl.md` is, and it outranks this file on every question of why.
It is not a specification anyone else should implement against; it is this build's third
serialisation (§9). And it is not a place to record what the projection *will* spell: a row
here is a node that exists, and a gap is a row in the table above with a reason on it.
