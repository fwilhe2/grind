<!--
SPDX-FileCopyrightText: 2027 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A script says what cells accept, how they are filtered and when they change colour

## Problem

A generator cannot give a spreadsheet a validation, a filter or a conditional-format rule.
`doc/generator-spec.md` §7 lists filters and rules as gaps ("none has been asked for yet") and does not
mention validations. So a generated table needs a shell script around its `.rhai`:

- `examples/cve/cve.sh` runs `sheet format-table` on every table, then `sheet rule` once per severity, with
  the severities and their colours written a second time beside the ones in `cve.rhai`.
- A price tracker with a rating column needs the same for its filter buttons, its list of accepted values
  and a colour per rating.

Whoever runs `grind build` alone gets a different document, and `grind test` cannot see what the wrapper adds.

## Proposal

Functions on a `Sheet` for the three. The model, the writer and the projection have them already: `validation`,
`filter` and `rule` in `doc/projection-sheet.md` are the spellings to start from, and §7 says so of `rule`.

Decisions to take:

- **The spelling of each**: a condition in display syntax through `formula(…)`, ODF syntax as
  `sheet rule` takes it, or both, as cells do (`doc/generator-spec.md` §3.2).
- **How a rule says its look**: the same words a cell's style has in a script.
- **Whether *Format as Table* is one call** (`App::format_table`: filter buttons, banding, totals, a name),
  or only the filter is.
- **Whether a filter may keep values**, or only put the buttons there. §7 calls a filter "a view of a
  document rather than its content"; the buttons are what the examples need.

## To do

- [ ] Take the four decisions, and write them into `doc/generator-spec.md` §4.
- [ ] Rules in `build/src/`, then validations, then the filter. Each can land alone.
- [ ] An error names the script's line: a bad condition, a range that does not parse.
- [ ] Tests for each: the built document holds what `grind sheet rule`, `validate` and `filter` would have
      written, and validates against the schema.
- [ ] `examples/cve`: move what the script can now say from `cve.sh` into `cve.rhai`, the colours once.
- [ ] `doc/generator-spec.md` §7, `doc/generator-guide.md`, `examples/grind.d.rhai`, the user guide and
      `CHANGELOG.md`.

## Caveats

- **Hidden rows and columns stay out**: `grind sheet hide` does it, and `cve.sh` needs it for one column.
- **The commands stay** for documents no script made.
- Sorting needs nothing here: a script puts its own rows in order before it pushes them.
