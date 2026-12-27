#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: MIT
#
# Build a text document that uses **every feature this build supports**, through the CLI and
# nothing else. `examples/sample-sheet.sh` is this script's spreadsheet twin, and the rule is the
# same one: a feature that lands without a line here is a feature nobody can see.
#
#   examples/sample-text.sh [output-directory]        # default: ./sample
#   GRIND=target/debug/grind examples/sample-text.sh  # a binary other than the one on PATH
#
# `cli/tests/cli.rs` runs it and fails the build if it stops working.
#
# What it deliberately cannot show, because nothing can do it yet: undo and redo (no session
# for text — see doc/cli-parity-text.md), tables, footnotes and fields.
#
# What it cannot show because a script is the wrong medium: R6. Editing one paragraph of this
# document changes one line of `git diff`, and opening it to read changes nothing at all —
# `text/tests/diffable.rs` is where that is held.

set -euo pipefail

# Numbers are spelled en-US on every machine, whatever its LANG or the settings say.
export GRIND_LOCALE=en-US

GRIND=${GRIND:-grind}
# Where this script is, so the generator's source next to it can be found whatever the
# working directory is.
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
out=${1:-sample}
mkdir -p "$out"
doc="$out/sample.fodt"
rm -f "$doc" "$out/sample.odt"

say() { printf '\n=== %s\n' "$1"; }

# The suite is one binary with an app under it, so every verb is `grind text <verb>`.
text() { "$GRIND" text "$@"; }
run() { text "$@" >/dev/null; }

# --- the document ---------------------------------------------------------------------------

say "a new document"
run new "$doc" --force

say "headings and paragraphs — the outline is implied by the levels, and nothing else"
# A new document is **one empty paragraph**, not zero blocks — a caret has to have somewhere to
# be, and LibreOffice writes the same thing for a blank page. So the first heading is *made out
# of* the block that is already there rather than inserted in front of it, which is what typing
# into a new document does; everything after it appends.
run kind "$doc" p1 --heading 1
run set "$doc" p1 'Field Notes'
run insert "$doc" --text 'Written entirely from a shell, which is the point.'
run insert "$doc" --heading 2 --text 'What a block is'
run insert "$doc" --text 'A paragraph, a heading or a list item. The body is a flat sequence.'
run insert "$doc" --heading 2 --text 'Addresses'
run insert "$doc" --text 'p12 is a position. #name and §2.1 survive edits above them.'

say "list items, nested — the model flattens them and the writer folds them back"
run insert "$doc" --list --text 'by position'
run insert "$doc" --list 2 --text 'invalidated by an insert above'
run insert "$doc" --list --text 'by bookmark'
run insert "$doc" --list --text 'by outline path'

say "a numbered list, and one switched from bullets to numbers"
run insert "$doc" --list --numbered --text 'write it'
run insert "$doc" --list 2 --text 'a bullet inside a numbered item'
run insert "$doc" --list --numbered --text 'read it again'
run insert "$doc" --text 'Switched:'
run insert "$doc" --list --text 'first a bullet'
run insert "$doc" --list --text 'and then a number'
run list "$doc" p16 --numbered

say "a second top-level section, so there is something to move"
run insert "$doc" --heading 1 --text 'Appendix'
run insert "$doc" --text 'Nothing to see here yet.'

say "spaces that XML would otherwise collapse, kept by re-encoding them as text:s"
run insert "$doc" --text 'columns:    one    two    three'

say "and the other two: a tab and a newline become text:tab and text:line-break"
run insert "$doc" --text "$(printf 'name\tvalue\nsecond line')"

say "text read from stdin, for the case where it is longer than a shell argument wants"
printf 'A paragraph piped in, so a script can write prose without quoting it.' \
    | run insert "$doc" --text -

# --- editing --------------------------------------------------------------------------------

say "set: replace a block's text by address"
run set "$doc" p2 'Written entirely from a shell, which is rather the point.'

say "kind: turn a paragraph into a heading, and back"
# Addressed relative to a *heading* rather than by number, and deliberately: the first draft
# of this script said p14, which was the position that block would have had if the two inserts
# above it had not happened. That is the failure mode `#name` and `§2.1` exist to avoid, and
# this script fell into it before the reader did.
run insert "$doc" '§1' --after --text 'Temporarily a heading'
run kind "$doc" p2 --heading 3
run kind "$doc" p2

say "delete: by range"
run delete "$doc" p2

# --- editing at a caret ------------------------------------------------------------------------
#
# What a cursor does, as opposed to what a script does. The CLI has these because rule 4 has no
# exception for the operations that feel like they belong to a UI — and because a shell that had
# them and the CLI did not would be a bug.

say "type: characters at a caret — find prints an address you can hand straight back"
run insert "$doc" --text 'One keystroke is line of git diff.'
run type "$doc" "$(text find "$doc" 'line of' | cut -f1)" 'one '

say "typed with --markdown, quotes and dashes come out as a typesetter sets them"
run insert "$doc" --text ' (typed with --markdown)'
run type "$doc" "$(text find "$doc" ' (typed with' | cut -f1)" --markdown '"Pages 4--6", say...'

# An offset composes with *any* spelling of a block, and that is the whole reason it is a
# separate part of an address rather than part of the p12 spelling: #typed+3 means the same
# place next week, and p15+3 stops meaning it the moment anything is inserted above. The
# argument that makes §2.1 worth having, one level further down.
say "a bookmark turns a caret into one that survives an edit above it"
run name "$doc" typed "$(text find "$doc" 'One keystroke' | cut -f1)"
# Typing at the anchor puts the text *before* it, so the anchor stays attached to the words it
# named rather than to a character count. #typed is now seven characters in.
run type "$doc" '#typed+0' 'Proof: '

say "split: the Return key — a block cut in two at an offset"
# Seven characters in, which is where the anchor now sits: the cut leaves "Proof: " behind and
# #typed follows its own text down into the second half.
run split "$doc" '#typed+7'

say "join: the Backspace key — and the first block's kind is the one that survives"
run join "$doc" "$(text find "$doc" 'Proof: ' | cut -f1)"

say "note: a footnote where its number goes, numbered with the rest; find reaches into it"
run note "$doc" "$(text find "$doc" ', which is rather' | cut -f1)" 'Each command here is one run of the grind binary.'
# A place in a note is its number's address, a slash, and the place in the note's own text.
run type "$doc" "$(text find "$doc" 'one run of' | cut -f1)" 'exactly '

say "break: Ctrl+Enter — the addresses start a page of their own, as LibreOffice writes it"
run break "$doc" "$(text find "$doc" 'Addresses' | head -n1 | cut -f1 | cut -d+ -f1)"

say "page-setup: the page itself — A5 on its side, 15 mm margins — and as it is, printed"
run page-setup "$doc" --paper a5 --landscape --margins 15mm
text page-setup "$doc"

say "erase: characters rather than blocks, so the block itself stays behind"
run erase "$doc" '#typed+0:#typed+7'

say "style: a named paragraph style over a range"
run style "$doc" p2 --style 'Text_20_body'

# The other half of "styled", and a different thing: `style` names a style the *document*
# defines, `format` sets the properties directly. Only the second survives a document this
# build authored from nothing, because it needs no declaration it cannot write —
# doc/text-core.md's Styles section is the whole of that split.
say "format: direct character formatting over a span of characters"
run format "$doc" 'p2+0:p2+7' --bold
run format "$doc" 'p2+8:p2+16' --italic --color navy
run format "$doc" 'p4+0:p4+11' --font Georgia --size 13pt --underline

say "format --show: what a toolbar reads before it writes"
text format "$doc" 'p2+0:p2+7' --show

say "and over a mixed span, only what every character agrees about — here, nothing"
text format "$doc" 'p2+0:p2+17' --show

# A link is a property of characters, like bold, and wears whatever formatting they have — so
# the bold span above becomes a bold link. `#name` links to a bookmark instead.
say "link: a span of characters linked to a URL"
run link "$doc" 'p2+0:p2+7' https://example.org/grind

say "link at a caret: the whole link around it, which is how a shell finds one to edit"
text link "$doc" 'p2+3'

say "and with a target, the whole link around the caret points somewhere else"
run link "$doc" 'p2+3' https://example.org/grind/guide

say "inspect: what a caret or a span is — its block, its emphases, its link — and what applies"
text inspect "$doc" 'p2+3'

# A table is a *block* in a text document (rng:16938) and its cells hold blocks in turn
# (rng:16126), which is why every verb above reaches inside one with no new vocabulary: the
# cells are `p12`, `p13`, … exactly as everything else is.
say "table: a grid of cells, each holding one empty paragraph"
run table "$doc" --rows 2 --columns 3

say "and its cells are ordinary blocks, so set and format reach into them"
first=$(text view "$doc" --marks | awk -F'\t' '$2 ~ /!r0c0$/ && !seen++ { print $1 }')
second=$(text view "$doc" --marks | awk -F'\t' '$2 ~ /!r0c1$/ && !seen++ { print $1 }')
text set "$doc" "$first" 'Region' >/dev/null
text set "$doc" "$second" 'Revenue' >/dev/null
text format "$doc" "$first:$second" --bold >/dev/null
text view "$doc" --marks | grep '!r0c'

say "table --show: which table a block is in, and how big it is"
text table "$doc" "$first" --show

say "table-header: its first row repeats at the top of every page it goes on over"
text table-header "$doc" "$first" >/dev/null
text table "$doc" "$first" --show

say "table-width: a narrower first column, and the next one takes the rest"
text table-width "$doc" "$first" 1 3cm >/dev/null
text table-width "$doc" "$first"

say "table-merge: two cells of its last row made one, and --unmerge makes them two again"
below=$(text view "$doc" --marks | awk -F'\t' '$2 ~ /!r1c0$/ && !seen++ { print $1 }')
beside=$(text view "$doc" --marks | awk -F'\t' '$2 ~ /!r1c1$/ && !seen++ { print $1 }')
text table-merge "$doc" "$below:$beside" >/dev/null
text view "$doc" --marks | grep '!r1c'
text table-merge "$doc" "$below" --unmerge >/dev/null
text view "$doc" --marks | grep '!r1c'

say "table-insert and table-delete: a row below its first, a column on its left, and both gone"
text table-insert "$doc" "$first" below >/dev/null
text table-insert "$doc" "$first" left >/dev/null
text view "$doc" --marks | grep '!r'
text table-delete "$doc" "$first" columns >/dev/null
added=$(text view "$doc" --marks | awk -F'\t' '$2 ~ /!r1c0$/ && !seen++ { print $1 }')
text table-delete "$doc" "$added" rows >/dev/null

say "table --cells: a table that arrives filled, as one pasted from a spreadsheet or a web page"
printf '<table><tr><th>Quarter</th><th>Units</th></tr><tr><td>Q1</td><td>40</td></tr></table>' |
    text table "$doc" --cells - --name Pasted >/dev/null
text view "$doc" --marks | grep 'Pasted!'

say "notes: every footnote and endnote and where it is cited — none here, so nothing"
text notes "$doc"

say "name: a bookmark, which is the named-range analogue"
run name "$doc" addresses '§1.2'

say "move: a whole section, addressed by its outline path"
text move "$doc" '§2' '§1' >/dev/null

say "replace: every occurrence, one undo step"
run replace "$doc" 'rather the point' 'the point'

# --- reading ---------------------------------------------------------------------------------

# --- layout ------------------------------------------------------------------------------------
#
# The line breaker is in the core (doc/text-layout.md, Path C), so the CLI can answer questions
# that are defined in terms of a line — which is exactly what a GUI's arrow keys ask. The CLI
# measures one unit per character; a GTK shell asks Pango and gets different numbers from the
# same engine.

say "view --width: the core breaks the lines, the CLI just prints them"
text view "$doc" '§2.2' --width 46

say "caret --down: the Down arrow, from a script"
text caret "$doc" 'p12+4' --down 1 --width 46

say "caret --home / --end: the visual line's ends, not the paragraph's"
text caret "$doc" 'p12+50' --home --width 46
text caret "$doc" 'p12+50' --end --width 46

say "outline: every heading, its level, and the address that finds it again"
text outline "$doc"

say "outline --filter"
text outline "$doc" --filter Address

say "view --marks: address and kind per block"
text view "$doc" --marks

say "view of one section, by outline address"
text view "$doc" '§2.2'

say "get: one block, by bookmark"
text get "$doc" '#addresses'

say "find: every occurrence, with an address per hit"
text find "$doc" 'flat'
say "find -i: the same, ignoring case — what the GNOME window's find bar asks"
text find -i "$doc" 'FLAT'

say "formatting: every block carrying a style of its own"
text formatting "$doc"

say "name with no name: every bookmark"
text name "$doc"

# A bookmark contributes no characters, which makes it the one part of a text document a
# reader cannot see at all — `doc/view-modes.md` §3.6. This is what an overlay draws, in the
# only place a pipe has for one: written into the text at the offset it anchors to. It is a
# reading and not an edit; the document is byte-identical after it.

say "view --names: where each bookmark anchors, which is otherwise invisible"
text view "$doc" --names | sed -n '1,14p'

say "words: what a status bar shows"
text words "$doc"

# --- the suite level --------------------------------------------------------------------------

say "info: the kind is read out of the file, not guessed from its name"
"$GRIND" info "$doc"

say "convert: the same document as a package"
"$GRIND" convert "$doc" "$out/sample.odt" >/dev/null
"$GRIND" info "$out/sample.odt"

# --- the projection: the whole document as plain text ------------------------------------------
# `doc/dsl.md` layer 0. The same document a third way — after the package and the
# flat form — spelled as something a person writes in any editor and a diff can read. A block is
# a node; character formatting is the notation this build already reads while you *type*
# (`**bold**`), so there is no fifth spelling of `**` anywhere in the suite.

say "project: the document as its projection"
text project "$doc" | sed -n '1,16p'

# A block answers to every name `loc.rs` gives it, so one line can be several addresses: p12 is
# where it *is*, #bookmark and §2.1.3 are what it *is*, and only the last two survive an edit
# above them. That is the map a code view's go-to box reads.
say "project --anchors: every address each line answers to"
text project "$doc" --anchors | sed -n '1,12p'

# It is a *form* as much as a view, so the verb that moves a document between forms reaches it.
say "convert: the same document a third way"
"$GRIND" convert "$doc" "$out/sample.grind" >/dev/null

say "every command takes a projection, because kind decides and nothing else does"
text view "$out/sample.grind" | sed -n '1,6p'

# R6 for the third form (D5): one keystroke is one line of diff. A block is one node, so typing
# into a paragraph rewrites that node and nothing else in the file.
say "one keystroke is one line of diff"
cp "$out/sample.grind" "$out/sample-before.grind"
text type "$out/sample.grind" p2 "Still " >/dev/null
diff -u "$out/sample-before.grind" "$out/sample.grind" | tail -n +3 || true

# And the same keystroke as `grind diff` reads it: the block, and the words that changed in it.
say "diff: the words a keystroke changed"
"$GRIND" diff "$out/sample-before.grind" "$out/sample.grind"

# Somebody else added to the version before: both changes in one file.
say "merge: the keystroke and somebody else's last paragraph"
cp "$out/sample-before.grind" "$out/theirs.grind"
text insert "$out/theirs.grind" --text 'Seen by somebody else.' >/dev/null
"$GRIND" merge "$out/sample-before.grind" "$out/sample.grind" "$out/theirs.grind" -o "$out/merged.grind"
"$GRIND" diff "$out/sample.grind" "$out/merged.grind"

# The suite-level verb reads the kind out of the file, which is what git needs to diff a package:
# with `*.odt diff=grind` in .gitattributes and `git config diff.grind.textconv "grind project"`,
# `git diff` shows an edited .odt as the blocks that changed (doc/init.md §3.8).
say "project at the suite level: what git's textconv runs on a package"
"$GRIND" project "$out/sample.odt" | sed -n '1,4p'

# Linting a projection puts each finding on its line and column in the file as written — the
# compiler's shape, which an editor's problem matcher reads (doc/editor-setup.md §6).
say "lint a .grind: each finding at file:line:col"
"$GRIND" lint "$out/sample.grind" || true

# --- lint: what the document says about itself ---------------------------------------------
# The word processor's half of `doc/dsl.md` §4.3: a heading level skipped, a link to a bookmark
# nothing declares, a style name the document never declares, and anything a `.grind` of it
# would not carry. Nothing is written — linting a file leaves its bytes exactly as they were.

say "lint --rules: what it checks"
text lint "$doc" --rules

# The one finding here is `doc/text-core.md`'s known loss, said out loud: this build carries
# style *names* and not style *definitions*, so a document it has written declares none — and
# the style `grind text style` put on a block really does point at nothing.
say "lint: this document"
text lint "$doc" || true

# The hints add what is a matter of taste: colours of one's own, and formatting done by hand
# where a heading or a named style would say it.
say "lint --hints: formatting done by hand"
text lint "$doc" --hints || true

# --- markdown: CommonMark in and out, the way the spreadsheet does CSV --------------------------
# Read by pulldown-cmark, written by `text/src/commonmark/`. What CommonMark cannot say
# (underline, colour, a picture's size) is not written; what the model cannot hold (a rule, raw
# HTML) is carried as its source.

say "export-md / import-md: CommonMark both ways"
text export-md "$doc" > "$out/sample.md"
sed -n '1,12p' "$out/sample.md"
text new "$out/from-md.fodt" --force
text import-md "$out/from-md.fodt" "$out/sample.md"
text outline "$out/from-md.fodt"

# A .md is a document of its own: every verb edits it in place, and only the edited lines change.
say "a Markdown file edited in place"
cp "$out/sample.md" "$out/edited.md"
text set "$out/edited.md" p2 'Edited in place.'
diff "$out/sample.md" "$out/edited.md" || true
text format "$out/edited.md" p2 --underline || true

# A picture is a file of its own beside the markdown — `picture.md`'s in `picture.images/`, named
# for its bytes so an unchanged document exports to unchanged files — and its alternative text is
# the `![alt]`. `--inline-images` would put it in the markdown as a `data:` URI instead.
say "image, alt and export-md: a picture out to markdown as a file beside it, and back"
pic="$out/picture.fodt"
# Eight pixels square, in one colour: the smallest PNG worth looking at, without a file for it.
printf '%s' 'iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAEUlEQVR4nGNQcGjAihiGlgQAygM4AbBvOSMAAAAASUVORK5CYII=' |
    base64 -d >"$out/dot.png"
rm -rf "$out/picture.images"
run new "$pic" --force
run set "$pic" p1 'A picture follows.'
run insert "$pic"
run image "$pic" p2 --from "$out/dot.png"
run alt "$pic" p2+0 'A dot' --description 'Eight pixels square, in one colour'
# Replaced in place: as wide as before, its alternative text kept.
run image "$pic" p2+0 --from "$out/dot.png" --replace
# What dragging a selected picture's handle and its body does: a new size, a new place.
run resize-image "$pic" p2+0 --width 2cm --height 2cm
cp "$pic" "$out/moved.fodt"
run move-image "$out/moved.fodt" p2+0 p1+2
text export-md "$pic" --out "$out/picture.md"
cat "$out/picture.md"
run new "$out/picture-back.fodt" --force
run import-md "$out/picture-back.fodt" "$out/picture.md"

# --- metadata: what the document says about itself ------------------------------------------
# `doc/metadata.md`. Written only when asked; the PDF below carries the same fields.

say "meta: a title, keywords and an author"
"$GRIND" meta "$doc" --title "A sample of everything" --keyword sample --keyword grind --author "Sample Author"

# --- pdf: the document on paper -------------------------------------------------------------
# `doc/pdf-export.md`. Typeset on the page the document states — A4 when it states none, since
# paper here is ISO 216 — in the fonts it names or their bundled twins, and the report says which
# it had to substitute.

say "contents: a table of contents at the top, its page numbers from the printed pages"
text contents "$doc" p1 --levels 2 >/dev/null
text view "$doc" p1:p5

say "export-pdf: the document on A4, and once more on A5 landscape"
text export-pdf "$doc" "$out/sample.pdf"
text export-pdf "$doc" "$out/sample-a5.pdf" --paper a5-landscape
say "export-pdf --without-properties: no title, author or date of its own"
text export-pdf "$doc" "$out/sample-bare.pdf" --without-properties
text pages "$doc" --paper a6
say "locate and hit: where a caret is on its page, and the caret a point there means"
text locate "$doc" p2+8
text hit "$doc" --page 1 300 120
say "preview: the first page as the PDF prints it, at screen resolution"
text preview "$doc" "$out/sample-page1.png"
say "a new document from a starter: a letter, its addresses and sign-off to fill in"
run new "$out/letter.fodt" --from letter --force
text view "$out/letter.fodt" p1:p3
say "a soft hyphen (U+00AD) is where a word may break: a hyphen shows only where it does"
run new "$out/hyphen.fodt" --force
run set "$out/hyphen.fodt" p1 "$(printf 'The Donau\302\255dampf\302\255schiffahrts\302\255gesellschaft runs a steamer.')"
text export-pdf "$out/hyphen.fodt" "$out/hyphen.pdf" --paper a7
text preview "$out/hyphen.fodt" "$out/hyphen.png" --paper a7
# A style can only come from a template (`doc/generator-spec.md` §3.5), so this one is built:
# `examples/typesetting/satz.fodt` declares a justified, hyphenated German paragraph style and
# a display size, and the script sets a paragraph and the kerning pairs in them.
say "typesetting: justified and hyphenated by German patterns, and kerning at display size"
"$GRIND" build "$here/typesetting/satz.rhai" -o "$out/satz.fodt" >/dev/null
text export-pdf "$out/satz.fodt" "$out/satz.pdf"
text preview "$out/satz.fodt" "$out/satz.png"

# --- import: a Word document becomes an ODF document -----------------------------------------
# `doc/docx-import.md`. One way in and never out, so this is the one step that cannot build its
# own input: nothing in this suite writes `.docx`, and the document is vendored at
# `docx/tests/data/sample.docx` — this script's own `sample.fodt`, saved as Word by the oracle.
# What arrives is the text, the headings, the lists with their numbering, the table, the
# formatting and the named styles, and a report counting what had nowhere to go — here,
# nothing, which is what `--strict` asserts.

say "import: a Word document becomes an ODF document"
"$GRIND" text import --strict --force "$here/../docx/tests/data/sample.docx" "$out/imported.fodt"
text outline "$out/imported.fodt"
"$GRIND" lint "$out/imported.fodt"
# To export a Word document there is no need for that file.
"$GRIND" text export-pdf --strict "$here/../docx/tests/data/sample.docx" "$out/from-word.pdf"

# --- spelling ----------------------------------------------------------------------------------
# `doc/spelling.md`. One language per document — the one named, else the one it states, else the
# one whose dictionary knows most of its words — and every misspelt word comes with an address,
# so the correction is a second command fed by the first. `lint` lists them too, as warnings.
# A document of its own, so the sample above keeps exactly the text it was typed with.

say "spell: every misspelt word, with an address and what it might have been"
spelling="$out/spelling.fodt"
text new "$spelling" --force >/dev/null
text set "$spelling" p1 'We recieve letters in English, and see https://exmaple.org.' >/dev/null
text insert "$spelling" --text 'Die Rechtschreibprüfung kennt auch Zusammensetzungen.' >/dev/null
text spell "$spelling" --suggest
say "spell --language de: the second paragraph is German, and says so in no style"
text spell "$spelling" p2 --language de
say "correct: the address spell printed, the word, and its replacement — one undo step"
text correct "$spelling" "$(text spell "$spelling" | grep recieve | cut -f1)" recieve receive >/dev/null
text spell "$spelling" p1
"$GRIND" lint "$spelling"
say "spell: seven languages — a French document is guessed as French from its common words"
french="$out/orthographe.fodt"
text new "$french" --force >/dev/null
text set "$french" p1 'Nous avons écrit à l’école, mais la lettre est arivée trop tard.' >/dev/null
text spell "$french" --suggest
say "settings: what holds for every document — kept here beside the sample, never your own"
# One text file and a variable for each entry that outranks it (`doc/settings.md`).
settings() { XDG_CONFIG_HOME="$out/config" "$GRIND" settings "$@"; }
rm -f "$out/config/grind/settings.kdl"
settings set spelling.text fr >/dev/null
settings set identity.name 'Ada Example' >/dev/null
settings set grammar.ignore builtin:double-space builtin:a-an >/dev/null
settings get spelling.text
GRIND_SPELLING_TEXT=off settings get spelling.text
settings unset spelling.text >/dev/null
cat "$out/config/grind/settings.kdl"

say "words: your own dictionary — kept here beside the sample, never in your real one"
# `grind words` reads and writes $XDG_CONFIG_HOME/grind/words; pointing that at the output
# directory keeps this script from touching the list of whoever runs it.
words() { XDG_CONFIG_HOME="$out/config" "$GRIND" words "$@"; }
rm -f "$out/config/grind/words"
words --add Grind >/dev/null
words --add recieve >/dev/null
words --remove recieve

# --- grammar ----------------------------------------------------------------------------------
# `doc/grammar.md`. The built-in checker: each finding with its address, its rule and the text it
# covers, so `correct` takes them back as they came. `lint` lists them too.

say "grammar: what the built-in checker finds, and correcting one"
grammar="$out/grammar.fodt"
text new "$grammar" --force >/dev/null
text set "$grammar" p1 'It is the the best of plans , and its a good one.' >/dev/null
text grammar "$grammar"
text correct "$grammar" p1+9 ' the' ''
text grammar "$grammar"

# --- build: a document generated from a script -------------------------------------------------
# `doc/dsl.md` layer 1. `examples/report.rhai` says a section per region once and lets the
# loop write them, with the same inline notation this document was typed with. The arrow points
# one way: a script produces a document and is never recovered from one.

say "build: a document generated from a script"
"$GRIND" build "$here/report.rhai" -o "$out/generated.fodt"
text view "$out/generated.fodt" | sed -n '1,8p'
text outline "$out/generated.fodt"
"$GRIND" lint "$out/generated.fodt"

# Every document of a directory, spreadsheets too: the document, the address in it, what is there.
say "search: which document says it, and where"
"$GRIND" search "$out" "report" | sed -n '1,5p'

# --- the user guide: the document every window's Help opens -------------------------------------

say "user-guide: the guide every window's Help opens, written out"
"$GRIND" user-guide "$out/user-guide.fodt"
text outline "$out/user-guide.fodt" | sed -n '1,5p'

# Anonymous: no name, no time and no printer left in the file; the title stays.
say "anonymous: the author taken out again, and every date"
"$GRIND" --anonymous meta "$doc"

printf '\n%s and %s\n' "$doc" "$out/sample.odt"
