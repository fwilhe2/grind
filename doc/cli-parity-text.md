<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# CLI parity — `grind text`

> **Whatever any GUI can do, the CLI can do. A UI-only feature is a bug.**
> — `doc/plan.md` rule 4, `CONTRIBUTING.md` §4, and `doc/suite.md`'s **R9**, per application

This file is that rule made mechanical, **for the word processor**. Every public method of
`grind_text::App` appears below exactly once, with the command that reaches it or the reason it
is not reachable. `cli/tests/parity.rs` reads `text/src/lib.rs` and `text/src/app/` and this
file, and fails the build when they disagree.

One of these per application, never a second section in the spreadsheet's: two apps sharing one
document would pass every check while covering half as much, and `parity.rs` asserts the
separation directly.

Format: one bullet per method, `` - `method` — how ``. "not exposed:" must be followed by a
reason; the test checks that too, because an unexplained exemption is how a ratchet quietly
stops ratcheting.

**A note on addresses.** Every command taking a block takes `p12`, `p12+40`, `p12:p20`,
`#bookmark` or `§2.1.3` — `grind_text::loc`, the crate's only 0↔1 conversion. Where a command
takes a *range* and is given a bare heading address, it means that heading's **whole section**,
computed from outline levels; that is what makes `grind text move report.fodt §3.2 §1` mean
what a person expects.

## Editing

- `set_text` — `grind text set <at> <text>`, or `-` to read it from stdin. Keeps the block's
  kind, its style and any bookmark on it: an anchor is a position, not content, and losing one
  because its sentence was rewritten would make `#intro` useless the first time anyone edited
  the paragraph it names
- `insert` — `grind text insert [<at>] --text <text>`, with `--after`, `--heading <level>` and
  `--list [depth]`, with `--numbered` for `1.` rather than a bullet. No address appends, which is what building a document from a script does
  most of the time
- `delete` — `grind text delete <range>`
- `set_kinds` — `grind text kind <range> --heading <level>` / `--list [depth] [--numbered]`, and
  neither flag makes the blocks paragraphs. A heading's address is that heading alone. `Title` and `Subtitle`
  are taken off, a style of the document's own stays. This is how a document gets its structure: the outline is implied by
  `text:outline-level` and nothing else
- `set_kind` — the same for one block, `grind text kind p3`
- `set_list` — `grind text list <range> [--numbered]`: the blocks become a list, or the list one
  of them is in switches whole between bullets and numbers, the lists nested in it left alone
- `set_style` — `grind text style <range> --style <name>` (and no `--style` to clear one)
- `set_char_style` — `grind text format <range> [--bold --italic --underline --strike --font
  --size --color --background]`, and no options to make the span plain again. The *direct*
  character formatting, which is what a toolbar's B and I write; it **replaces** rather than
  adds, for the reason `grind sheet style` does — a read, one field and a write is a UI that
  cannot drift from a script
- `set_link` — `grind text link <range> <target>`, where the target is a URL or `#name` for a
  bookmark; `--remove` unlinks, and at a bare caret unlinks the whole link it touches.
  Formatting is untouched, and one undo step either way
- `link` — `grind text link <range>` with no target, over a range: the one target every
  character agrees on, printed as `<range>\t<target>`. What a link button reads before it writes
- `link_at` — `grind text link <at>` with no target, at a caret: the whole link the caret
  touches, its extent and its target — how "edit this link" finds one
- `link_span` — `grind text link <range> --remove`: the range itself, or at a caret the whole
  link it touches, which is what a window's Link and Remove Link act on
- `link_here` — `grind text link <range> <target>`: links the range, or at a caret retargets the
  link it touches or puts the target in as its own linked text, as a window's Ctrl+K does
- `move_blocks` — `grind text move <range> <to>`, which is the verb `§2.1.3` addressing exists
  for
- `move_section` — `grind text move §3 §1`, a heading's section to before another heading; an
  outline drop downwards lands after the target's section, which is before the heading that
  follows it
- `move_section_by` — the same command, naming the heading before or after: Move Section Up and
  Down in a window pick that heading for you
- `replace` — `grind text replace <needle> <replacement>`, one undo step for the whole document
- `set_bookmark` — `grind text name <name> <at>`, and `--delete` to remove one

## Editing at a caret

The five operations a cursor performs, as opposed to the ones a script performs. They are in
the core rather than in a shell because the terminal, GTK and web shells would otherwise each
answer "what happens when you press Return at the end of a heading?" separately and disagree
(`doc/text-layout.md`); they are on the CLI because rule 4 does not make an exception for the
operations that feel like they belong to a UI.

- `in_note` — every address of `get`, `set`, `type`, `erase`, `split` and `format` may name a
  place in a footnote or endnote: its mark's place, a slash and the place in the note
  (`p12+40/p1+3`). The verb runs on the note's paragraphs as blocks, and what it leaves is the
  note's text in one undo step; a note holding a field, a picture, a link or a list is refused
- `insert_note` — `grind text note <at> <text> [--endnote]`, or `-` for stdin: a new note cited
  there, every note counted again in the same undo step; refused in a table cell, in a Markdown
  document, and where the class is counted again on every page
- `note_near` — a window's Edit Note… finds the note cited at the caret or just before it;
  `grind text notes` lists every note with its place and text
- `set_note_text` — a window's Edit Note… gives back the edited text; `grind text set
  <mark>/p<n>`, `split` and `erase` change a note's paragraphs one by one
- `insert_text` — `grind text type <at> <text>`, or `-` for stdin. The text takes the style of
  the run at the caret, preferring the one to its left, and its hyperlink only from *inside*
  one — text typed at either edge of a link is not part of it. One `SetBlock` underneath,
  so a keystroke splices: one character changed is one line of `git diff`
  (`text/tests/diffable.rs`)
- `type_markdown` — `grind text type <at> <text> --markdown`. The same edit with the
  markdown-shaped notation read as it lands (`grind_text::markdown`): `**bold**`, `*italic*`,
  `__underline__`, `~~struck~~`, `` `code` ``, `[label](target)`, `# ` and ```` ``` ````. One action for the whole
  string, so one undo step
- `erase` — `grind text erase <range>`, where the range is characters — `p3+12:p3+20`, or a bare
  address for a whole block's text. Crossing a block boundary closes it up and leaves one block
  carrying the first one's kind and style, in **one** undo step; a bookmark inside the erased
  span survives, collapsed to the caret, and one whose whole block goes does not
- `enter` — `grind text split <at>`. The Return key: `split_block`, except that on an empty list
  item it leaves the list a level, which is how a second Return ends a list
- `split_block` — `grind text split <at>` everywhere but an empty list item. The second half keeps
  the first's kind and style, except that a heading split at its very end leaves a body paragraph
- `break_page` — `grind text break <file> p3+12`. Ctrl+Enter: the paragraph split there and the
  second part starting a page, written as LibreOffice writes it (`doc/odt-format.md` §5c fact 58).
- `set_page_break` — `grind text break <file> p3`, and `--remove` to take one away: a break
  made here goes as it came, and LibreOffice's own Ctrl+Enter style goes with its style.
- `starts_page` — `grind text pages`, which begins a page at every block it is true of
- `join_block` — `grind text join <at>`. The Backspace key, named from the block above it. The
  first block's kind and style are what survive
- `insert_image` — `grind text image <at> --from <path>`. One caret position, like a tab — the
  MIME type is read from the file's content, a file that is no picture is refused unless `--mime` names one, and
  `--width`/`--height` are ODF lengths, both optional
- `link_picture` — `grind text image <at> --from <path>` in a Markdown file, with `<path>` in its
  directory or below: the picture is linked there rather than copied
- `replace_image` — `grind text image <at> --from <path> --replace`. The picture at `<at>` given
  new bytes: as wide as it was, its height from the new picture's shape, its anchor and
  alternative text kept
- `set_image_alt` — `grind text alt <at> <title> [--description <text>]`. A picture's
  alternative text (`svg:title`, `svg:desc`), which is also what Markdown's `![alt]` carries
- `resize_image` — `grind text resize-image <at> --width <length> --height <length>`. Dragging
  a selected picture's handle; both lengths are written as given
- `move_image` — `grind text move-image <from> <to>`. Dragging a selected picture to another
  place in the text, one undo step; a paragraph that held only the picture goes with it
- `import_markdown` — `grind text import-md <source> [<at>]`, or `-` for stdin: CommonMark read
  by `pulldown-cmark` (`text/src/commonmark/`) and inserted as blocks, in one undo step.
  Headings, nested lists, bold/italic/strike, `code`, links, fenced code, pipe tables and
  pictures map onto the model — a picture from a `data:` URI or a relative path beside the
  markdown file, and its source when it cannot be found; raw HTML, rules, front matter and
  reference definitions are carried as their source in the `Markdown Source` style
  (`doc/markdown.md` §2); an ordered list becomes a bulleted one in an ODF document, a named
  loss
- `export_markdown` — `grind text export-md [range] [--out <path>] [--images-dir <dir> |
  --inline-images]`: the writer for the same format, which is ours since the model is the
  source. Pictures are files beside the markdown (`README.images/img-<hash>.png`, named for
  their bytes) or `data:` URIs; underline, colour, size, bookmarks and a picture's size have no
  CommonMark spelling and are not written
- `insert_table` — `grind text table <at> --rows <n> --columns <n>`. A grid of cells, each
  holding one empty paragraph, in **one** undo step. A cell holds *blocks* — the body's own
  production (rng:16126) — so every other verb here reaches inside one unchanged: `p12` is the
  twelfth block whether it is in a table or not
- `insert_table_with` — `grind text table <at> --cells <rows>`: a table filled from
  tab-separated rows or an HTML table, as one pasted from another program arrives
- `paste_table` — `grind text table <at> --cells <rows>`, with `--after` for a caret past a
  block's start: where a pasted table lands
- `set_header_rows` — `grind text table-header <at> [rows]`: the table's first rows, repeated on
  every page it goes on over; 0 marks none
- `column_widths` — `grind text table-width <at>`: each column's width, as it is printed
- `set_column_width` — `grind text table-width <at> <column> <width>`: the table keeps its width,
  and the next column gives or takes the difference
- `equal_columns` — `grind text table-width <at> --equal`
- `merge_cells` — `grind text table-merge <range>`: the cells between two blocks of a table made one
- `unmerge_cells` — `grind text table-merge <range> --unmerge`
- `insert_table_lines` — `grind text table-insert <range> above|below|left|right`
- `delete_table_lines` — `grind text table-delete <range> rows|columns`
- `table` — `grind text table <at> --show`. Which table a block is in, how big it is, which
  blocks it is made of and how many of its rows are heading rows; the extent is derived from the cells rather than stored, so this is the
  one answer four shells share instead of computing four times

## Layout

`doc/text-layout.md`, decided on Path C: line breaking and every caret operation defined in
terms of a *line* live in `grind_core::layout`, and the shell supplies font metrics through the
`Metrics` trait. The CLI's provider measures **one unit per character**, which is what makes
this section possible at all — before it, rule 4 had no answer for Down-arrow, because the CLI
had no width and therefore no lines.

- `layout_block` — `grind text view --width <columns>`, which prints what any shell would draw
  at that width. Without `--width` a block is one line, which is what `view` always printed
- `compose` — not exposed: a composition is an input method's state *between* keystrokes, and
  a command line has no input method. It shows what `grind text type <at> <text>` would, and
  is gone again before the commit's typing, which is the property its test asserts
- `caret_line` — `grind text caret <at> --down <n>`, negative to go up. Crosses block
  boundaries, so down from the last line of a paragraph lands on the first line of the next;
  at the document's own top or bottom it stops rather than erroring
- `caret_line_bounds` — `grind text caret <at> --home` / `--end`. The **visual** line's ends,
  not the paragraph's, which is the whole difference between an editor and a `set_text` front
  end
- `caret_x` — `grind text caret`, which computes the goal column from it before moving. A shell
  holds that value across a run of Down keystrokes so the caret returns to the column it
  started in; a single CLI invocation has no run to remember, so it measures fresh

## History

- `undo` — not exposed: **no session yet.** Each invocation loads the file, applies one command
  and writes it back, so history dies with the process unless it is carried in a file — which
  is what `grind sheet`'s `--session` does through `grind_sheet::Session`. Doing the same here
  means making `grind_text::Action` serialisable, and that is a decision about the model rather
  than about the CLI. No shell can undo a text document either, so this is not a parity gap
- `redo` — not exposed: the same reason, and it arrives with `undo` or not at all
- `can_undo` — `grind info`, and the `can_undo` field of every JSON report
- `can_redo` — `grind info`, and the `can_redo` field of every JSON report
- `undo_name` — `grind info`, which prints `undo: Typing in B4`, and the `undo` field of every JSON
  report
- `redo_name` — the same, as `redo:` and the `redo` field
- `touched` — not exposed: it is where a window lights up what an undo brought back, and the
  CLI draws nothing; `grind diff` says what changed between two files
- `landed` — not exposed: it is where a window puts its caret after an undo or a redo, and the CLI has
  no caret to put anywhere

## Documents

- `open_file` — every subcommand that takes a file
- `open_bytes` — not exposed: the CLI has a filesystem, and this is its twin for shells that do
  not (`doc/plan.md` rule 5). `grind convert` covers the same ground for a user
- `insert_contents` — `grind text contents <file> <at>`, with `--levels` and `--title`
- `update_contents` — `grind text contents <file>`, and before `export-pdf`, `preview`,
  `pages`, `locate` and `hit` typeset, in memory
- `has_contents` — `grind text contents <file>` asks it, refusing a document with none
- `open_markdown` — every subcommand that takes a `.md` file: a Markdown document opened as
  itself, its pictures found beside it (`doc/markdown.md`)
- `is_markdown` — not exposed: it is what a window asks to hide the formatting Markdown cannot
  say. The CLI refuses that formatting with the same error the core gives (`Error::Unsayable`)
- `save_markdown` — every command that changes a `.md` file, through `save_file`: the edited
  blocks written, the rest as the file's own bytes
- `open_read_only` — `grind user-guide <file>` writes the document every shell's Help opens
  this way. The CLI needs no read-only mode: every command that does not edit leaves the file
  as it was
- `open_document` — `grind text export-pdf letter.docx out.pdf` and `export-md`, which hold what the Word
  import read without a file in between
- `lint_apart` — not exposed: `lint` from a copy, for a shell to run on a worker thread.
- `take_over` — not exposed: `open_bytes` with the slow half already done in an `App` of a
  worker thread's own, so that a window can hold what was read. An invocation has no thread to
  keep free
- `is_read_only` — not exposed: only a document opened with `open_read_only` answers yes, and
  the CLI opens none that way
- `save_file` — `grind text new`, and every command that changes something
- `source_form` — not exposed: every command saves a file in the form it has; this tells a shell
  without a filesystem which that is
- `copy_to_write` — not exposed: a window's recovery copy (`doc/recovery.md`). A command saves
  what it did before it ends.
- `is_cut_short` — said on standard error by every command that opens such a file.
- `save_bytes` — not exposed: the `*_bytes` twin of `save_file`, for shells without a
  filesystem. Nothing a user can ask for is missing while `save_file` is here
- `set_anonymous` — `--anonymous` on any command that saves, and the setting
  `identity.anonymous` for every one
- `meta` — `grind meta`, which reads the same fields from the file
- `set_meta` — `grind meta <file> --title … --subject … --description … --keyword … --author …`,
  which writes the same fields into the file
- `project` — `grind text project`, which prints the document as its projection
  (`doc/dsl.md` §3): the same plain text a `.grind` file holds and a shell's code view
  shows, from the same function. `--tokens` prints the token map and `--anchors` the span map,
  one line each. The span map is richer here than on the spreadsheet's side, because a block
  answers to more than one address — `p12`, `#intro` and `§2.1.3` are all it, and all three are
  anchored. Reading a projection back needs no verb: the form is sniffed from the bytes, so
  every command already takes one. `grind convert report.fodt report.grind` writes one.
  `grind project` is the suite-level twin: the kind is read out of the file, for a caller
  such as git's `textconv` that cannot say it, and the output is this verb's.
- `source_anchors` — `grind text project <file> --anchors --as-read`: the span map of the
  `.grind` as somebody wrote it rather than of the projection this build writes, in
  `--anchors`' own shape, so an editor can find an address in the text it has open. Empty for
  a document read from another form, which the flag reports as an error. `grind lsp` is its
  other caller (`doc/init.md` §5)

## Reading

- `diff` — `grind diff <before> <after>`, the suite-level verb, which reads the kind out of both
  files; block by block: added, removed, moved, reformatted, and a changed block word by word.
  `--format json` for scripts and `--exit-code` to fail when they differ
- `merge_changes` — `grind merge <base> <mine> <theirs> -o <out>`, the suite-level verb, which reads
  the kind out of the files (`doc/merge.md`); block by block. Each clash is listed with both versions,
  with nothing written and exit status 1, or settled by `--prefer mine|theirs`. Also a git merge
  driver, as its help says
- `get_viewport` — `grind text view [<range>]`, one block per line; `--marks` prefixes each with
  its address and kind, and `--names` writes each bookmark in where it anchors, as `‹intro›`
  (`doc/view-modes.md` §3.6). That last one is not decoration: a bookmark contributes no
  characters, so it is the one part of a text document a reader cannot see at all, and
  `BlockView::marks` is what every shell draws it from. Not with `--width` — a mark is a
  position in a block and wrapping is a separate question about lines
- `block_count` — `grind text words`, and `grind info`
- `input_text` — `grind text get <at>`, which prints what an editor would show for the block:
  the text that, given back to `grind text set`, leaves it exactly as it is
- `resolve` — every command that takes an address; it is what turns `#intro` or `§2.1` into a
  block, against the document as it now is
- `resolve_range` — every command that takes a range of blocks
- `resolve_caret` — every command that takes a caret: `type`, `split`. It is what makes `p3+12`
  mean something, having been a spelling `loc` parsed and nothing consumed until S7
- `caret_of` — what a window's Go to box and a finding's link resolve with; the CLI resolves the
  same addresses with `resolve_caret`, and a place in a note through `in_note` rather than at
  its mark
- `resolve_caret_range` — `grind text erase <range>`. A second resolver rather than a flag on
  the first, because an end with no offset of its own means the **end** of its block here and
  the start of it there, and `p3` has to mean the span a person would point at
- `section` — the same commands, for a bare heading address: `grind text delete §3.2` removes
  the section rather than the heading line. Computed from outline levels, because the body has
  no such container
- `outline` — `grind text outline`, one line per heading with its `§` address, level and text.
  `--filter` narrows it. The spreadsheet's `calculations` for prose
- `formatting` — `grind text formatting`, every block carrying a style of its own. "Why is this
  paragraph different?", answered in one place
- `char_style` — `grind text format <range> --show`, one `property<TAB>value` line per property
  the span agrees about. What a toolbar reads before it writes, and the reason a mixed selection
  shows neither state: agreement is the answer, not the first character's opinion
- `find` — `grind text find <needle>`, with a `p12+40` address per hit
- `find_ignoring_case` — `grind text find -i <needle>`, the same ignoring case, which is what
  the GNOME window's find bar asks
- `lint` — `grind text lint`, and `grind lint` at the suite level. `doc/dsl.md` §4.3's rules
  over one document: a heading level skipped, a link to a bookmark nothing declares, a style name
  the document never declares, an off-palette colour, a heading made by hand and a paragraph formatted by hand (all three with
  `--hints`), anything a `.grind` of it
  would not carry, and a misspelt word. `--rules` lists them, `--off <rule>` silences one, and an *error*-severity
  finding exits non-zero. Nothing is written
- `set_lexicon` — `grind text spell` and `grind text lint`, which attach `grind_spell`'s dictionary for the document's language (`doc/spelling.md`); `--language` names one
- `set_checker` — `grind text grammar` and `grind text lint`, which attach the built-in checker with the style level the setting `grammar.style` gives (`doc/grammar.md`)
- `grammar` — `grind text grammar [range]`, one finding a line with its address, rule, kind and the text it covers
- `grammar_at` — `grind text grammar p12`, whose lines give each finding's address
- `note_grammar` — the same verb, for the footnotes and endnotes cited in the range, each address `p12+40/p1+3`
- `spelling_language` — `grind text spell`, which prints the language it checks in, and why, on stderr
- `language` — `grind text spell` without `--language`: the language the document states is the second thing asked
- `misspellings` — `grind text spell [range]`, one `p12+40<TAB>word` line per misspelt word, and `grind text lint`'s `misspelt` rule
- `note_misspellings` — the same verb, for the footnotes and endnotes cited in the range, each address `p12+40/p1+3`
- `suggest` — `grind text spell --suggest`, a third column with what each word might have been
- `correct` — `grind text correct <at> <word> <with>`, one undo step, the word's formatting kept
- `correct_flag` — `grind text correct`, given the text `grind text grammar` printed for the finding
- `counts` — `grind text words` — blocks, headings, words, characters
- `counts_between` — `grind text inspect <file> <range>`, whose `words` and `characters` lines are a span's
- `font_generics` — `grind text export-pdf`, `pages` and `preview`, which fall back to a face of the declared kind when a family is not installed; nothing prints the map on its own
- `layout_block_set` — `grind text export-pdf`, `pages` and `preview`, for a paragraph set as its style says: a first-line indent, tabs at the stops it names (`style:tab-stops`, `style:tab-stop-distance`), an alignment; `grind text view --width` lays out without them, as a terminal does
- `level_indent` — `grind text export-pdf`, `pages` and `preview`, which set a numbered heading's label and text where its outline level places them (`doc/odt-format.md` §5c fact 20); nothing prints the indents on their own
- `level_picture` — the same three verbs, which draw a picture bullet where its level puts the label (`doc/odt-format.md` §5c fact 41); nothing prints the picture on its own
- `label_look` — the same three verbs, which set a heading's number or a list item's label in the character style its level names (`doc/odt-format.md` §5c fact 85); nothing prints the style on its own
- `outline_affixes` — the same three verbs, which show a chapter field's plain number without its level's prefix and suffix (`doc/odt-format.md` §5c fact 83); nothing prints the affixes on their own
- `tab_over_margin` — the same three verbs, which keep a tab stop past the right margin where the document's settings say so (`doc/odt-format.md` §5c fact 32); nothing prints the setting on its own
- `paragraph_spaces_add` — the same three verbs, which keep the larger of two paragraphs' spaces where the document's settings say so (fact 46); nothing prints the setting on its own
- `table_look` — `grind text export-pdf`, `pages` and `preview`, which draw a table at its own column widths with its cells' fills, borders and padding and repeat its heading rows; `grind text table --show` prints its shape, not its look
- `notes` — `grind text notes <file>` lists each one: where it is cited, its class, its mark and its text; `grind text export-pdf` and `preview` set every footnote at the foot of the page its citation is on
- `note_look` — the same two verbs, which draw the rule over a page's footnotes and set each citation in its configured style (`doc/odt-format.md` §5c fact 67); nothing prints the configuration on its own
- `marginals` — `grind text export-pdf` and `preview`, which draw the header and footer on every page; nothing prints them on their own
- `resolve_style` — the same, for a header or footer paragraph's style
- `shown` — the same, for how each piece of a header or footer paragraph looks
- `master` — the same, for every master page by name: a paragraph whose style names one opens a page on it anywhere (`doc/pdf-export.md`b), which `grind text export-pdf`, `pages` and `preview` draw
- `rest_master` — the name of the master the body's pages are set on, read by the same three verbs
- `styles_generation` — `grind text pages` and `export-pdf`, through the session that sets pages
  again after an edit; nothing prints it, a number with no meaning outside the process
- `paragraph_shared` — `paragraph`'s answer without a copy, for setting every page; the same verbs
- `revision` — `grind text pages` and `export-pdf`, through the session that sets only the pages
  an edit changed; nothing prints it, a number with no meaning outside the process
- `changed_since` — the same, for which blocks changed since a revision
- `font_families` — `grind text export-pdf`, `pages` and `preview`, which look on the machine for
  every family the document names; `export-pdf` says what each one was set in
- `visit_pictures` — the same three verbs, which look on the machine for the families a metafile
  picture's text names too (`doc/metafile-format.md`); nothing prints the pictures' bytes on their own
- `paragraph` — `grind text pages` and `export-pdf`, which lay every block out by its resolved paragraph style (`doc/pdf-export.md`); no verb prints a style's resolution on its own yet
- `paragraph_defaults` — `grind text pages` and `export-pdf`, whose page breaks honour the default paragraph style's widows and orphans (`doc/odt-format.md` §5c); no verb prints them on their own, since they mean nothing apart from a page
- `set_page` — `grind text page-setup <file> --paper a5 --landscape --margins 15mm`, and with
  nothing to set it prints the page; written over the master page's layout and nothing else
  (`doc/odt-format.md` §5c fact 59)
- `page` — `grind info`, whose `page` line (and JSON `page` object) is the page the master page names, or the A4 a document stating none prints on (`doc/pdf-export.md`)
- `bookmarks` — `grind text name` with no name, which lists them all; and `grind text name
  <name>` prints where one is

## Not reachable, and why

- `new` — not exposed: constructing an `App` is what every subcommand does before anything
  else. `grind text new` writes an empty document, which is the user-visible half
- `set_observer` — not exposed: the core pushes changes to shells that stay running
  (`doc/plan.md` rule 3). A CLI process exits before a notification could matter, and there is
  no user-facing behaviour behind it

## Beyond `App`

Reachable from the CLI, but not `App` methods, so the test does not track them:

- `grind info` and `grind convert` — suite-level verbs, which read the document's kind out of
  the file (`grind_core::kind`) rather than trusting its name, and route accordingly
- `grind_text::loc` — the addressing module, this crate's only 0↔1 conversion. Free functions,
  used by every command that takes an address and by the outline's own `§` spellings
- `grind text import` — `grind_docx::import_file` plus `grind_text::write_file`
  (`doc/docx-import.md`), the word processor's `grind sheet import`. Deliberately not an `App`
  method: an import is a file-to-file translation producing a new ODF document, and every shell
  reaches the same filter through `grind_docx::open` before `App::open_bytes` ever sees a byte

## Beyond `App`

PDF export is not an `App` method: the font stack and the PDF writer live in their own crate
(`grind-print`, `doc/pdf-export.md`) so that `grind-text` stays font-free. Its one entry point,
`grind_print::export`, is reached by `grind text export-pdf FILE OUT [--paper a4] [--title …]`.
