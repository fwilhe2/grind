#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# mac-frames.sh <grind-mac> <grind> <out>
#
# M2's exit criterion (doc/macos-shell.md), run by `artifacts.yml`'s `macos` job:
#
#   1. every R7 document and the sample spreadsheet is drawn with `--render-to` **twice in each
#      appearance**, and the two frames must be the same bytes — decision 9's reproducibility,
#      with the PNG signature checked so two empty files cannot agree their way past it — and
#      the dark frame must differ from the light one, or `--dark` reached nothing;
#   2. every one of them is **opened in a real window through a drive** that waits for it to
#      draw and snaps it, so a document that cannot be opened by the application, rather than
#      only by the renderer, fails here;
#   3. M3's: a drive moves the selection with the arrows, grows it with Shift, collapses it with
#      Esc and sends it to G20 through Go To and the name box, and the transcript has to say so
#      after each step — keys that took the path a real key takes, through the user's own
#      bindings;
#   4. M4's: an untouched open writes nothing, bytes and modification time; a driven edit —
#      a number and a formula typed in display syntax — is saved in place, lints clean and
#      reads back as typed; and an edited import leaves its workbook, and the folder beside it,
#      alone;
#   5. M5's: a copy in the application is on the system pasteboard as the cells' tab-separated
#      input text, and text another application put there pastes as a rectangle of cells;
#   6. M6's: every vendored Writer document and the sample text document is drawn and opened
#      as the spreadsheets are, and a drive types `**bold**` onto a page and composes `é`
#      through `setMarkedText`, which the saved file has to project as bold and accented;
#   7. M7's: a label made bold, a currency's decimals stepped, a cell coloured and cleared and
#      another coloured and kept, all through the Format menu or its keys, and the projection
#      says each; and on a page, a heading from the Paragraph menu and ⌘I-then-type in italic;
#   8. M8's: `=SUM`, ↓, ↑ and Tab take SUM from the assist's offers; choosing a Problems row in the
#      sidebar lands on its cell on another sheet; and with every overlay on and the source pane
#      open, a save writes the bytes that were read.
#
# **What it says is public.** A job's log needs admin rights to read, so the script reports its
# own progress — and, when it fails, the last command's output — as one workflow annotation on
# exit, which the public API serves to anyone (`check-runs/<job>/annotations`). That is how a
# session with no credentials learns why this job went red.
#
# Every step is bounded: a GUI process that manages to put an alert up on a runner would
# otherwise wait for a click until the job's own limit.
#
# Written for the bash 3.2 macOS ships as /bin/bash: no empty arrays under `set -u`, no
# associative arrays.

set -euo pipefail
# The runner's LANG would otherwise give new documents a locale the frames were not taken in.
export GRIND_LOCALE=none

mac="$1"
grind="$2"
out="$3"
mkdir -p "$out"

progress="$out/progress.txt"
log="$out/last.log"
: > "$progress"
: > "$log"

# A line of progress: on the job's log, and in the annotation made on exit.
say() {
    echo "$*"
    echo "$*" >> "$progress"
}

fail() {
    echo "mac-frames: $*" >&2
    echo "FAILED: $*" >> "$progress"
    exit 1
}

# One annotation, on exit, with everything said — and the last command's output when the exit
# was a failure, whether `fail` said so or `set -e` did. Newlines are `%0A` in a workflow
# command, and a `%` has to be escaped first.
report() {
    local status=$?
    [ -n "${GITHUB_ACTIONS:-}" ] || return 0
    local level=notice
    if [ "$status" -ne 0 ]; then
        level=error
        {
            echo "--- exit $status; the last command said:"
            tail -n 30 "$log"
        } >> "$progress"
    fi
    local body
    body="$(awk 'BEGIN { ORS = "%0A" } { gsub(/%/, "%25"); gsub(/\r/, ""); print }' "$progress")"
    echo "::$level title=mac-frames on macOS $(sw_vers -productVersion)::$body"
}
trap report EXIT

# Run a command with a time limit, since `timeout` is not part of macOS. Its output is kept in
# `$log` for `report`, and passed on, so a caller redirecting it still gets it.
bounded() {
    local seconds="$1"
    shift
    : > "$log"
    "$@" > "$log" 2>&1 &
    local pid=$!
    ( sleep "$seconds" && kill -9 "$pid" 2>/dev/null ) &
    local watchdog=$!
    local status=0
    wait "$pid" || status=$?
    kill "$watchdog" 2>/dev/null || true
    wait "$watchdog" 2>/dev/null || true
    cat "$log"
    [ "$status" -eq 0 ] || echo "\`$(basename "$1") ${*:2}\` exited $status" >> "$progress"
    return "$status"
}

is_png() {
    [ "$(head -c 8 "$1" | xxd -p)" = "89504e470d0a1a0a" ]
}

# The sample spreadsheet, built through the CLI out of every feature this build has.
GRIND="$grind" examples/sample-sheet.sh "$out/sample" > /dev/null

drive="$out/open.drive"
cat > "$drive" <<'EOF'
# Let the window draw, then keep a picture of it.
wait 1
snap window
EOF

for doc in sheet/tests/data/kb/*.fods "$out/sample/sample.fods"; do
    name="$(basename "$doc" .fods)"
    say "== $name"
    for look in light dark; do
        for n in 1 2; do
            frame="$out/$name-$look-$n.png"
            if [ "$look" = dark ]; then
                bounded 60 "$mac" "$doc" --render-to "$frame" --dark
            else
                bounded 60 "$mac" "$doc" --render-to "$frame"
            fi
            is_png "$frame" || fail "$frame is not a PNG"
        done
        cmp -s "$out/$name-$look-1.png" "$out/$name-$look-2.png" \
            || fail "$name: two $look renders of the same document differ"
        rm "$out/$name-$look-2.png"
    done
    if cmp -s "$out/$name-light-1.png" "$out/$name-dark-1.png"; then
        fail "$name: the dark frame is the light one — --dark reached nothing"
    fi
    say "   reproducible in both appearances, and the two differ"

    bounded 120 "$mac" "$doc" --drive "$drive" --out "$out/$name-window" \
        || fail "$name: the drive that opens it failed"
    is_png "$out/$name-window/window.png" || fail "$name: no snapshot of its window"
    say "   opened in a window, snapshot kept"
done

say "== selection"
cat > "$out/select.drive" <<'EOF'
key right
key down
key shift+down
key escape
key cmd+l
type g20
key return
wait 0.5
snap g20
EOF
bounded 120 "$mac" "$out/sample/sample.fods" --drive "$out/select.drive" --out "$out/select" \
    > "$out/select.txt" || fail "the selection drive failed: $(cat "$out/select.txt")"
cat "$out/select.txt"
expect() {
    grep -q "^step $1: .*selection $2\$" "$out/select.txt" \
        || fail "after step $1 the selection is not $2"
}
# The sample leaves its filter on, hiding rows 2, 5, 6 and 7, so ↓ from B1 lands on B3: the
# arrows step over a row the user cannot see, as every other shell's do.
expect 1 'B1'
expect 2 'B3'
expect 3 'B3:B4 (active B4)'
expect 4 'B4'
expect 7 'G20'
say "   arrows, Shift, Esc and a typed place all land where they should"

say "== editing and saving"
# An untouched open writes nothing: the bytes and the modification time both stay.
cp "$out/sample/sample.fods" "$out/untouched.fods"
before_sum="$(shasum "$out/untouched.fods" | cut -d' ' -f1)"
before_time="$(stat -f %m "$out/untouched.fods")"
printf 'wait 2\n' > "$out/wait.drive"
bounded 120 "$mac" "$out/untouched.fods" --drive "$out/wait.drive" --out "$out/untouched" \
    > /dev/null || fail "the drive that only opens a document failed"
[ "$(shasum "$out/untouched.fods" | cut -d' ' -f1)" = "$before_sum" ] \
    || fail "opening a document and touching nothing changed its bytes"
[ "$(stat -f %m "$out/untouched.fods")" = "$before_time" ] \
    || fail "opening a document and touching nothing rewrote it"
say "   an untouched open writes nothing"

# A driven edit is stored the way a typed one is — display syntax in, ODF's out — and saved in
# place: the file lints clean and reads back as typed.
cp "$out/sample/sample.fods" "$out/edited.fods"
cat > "$out/edit.drive" <<'EOF'
key cmd+l
type Z90
key return
type 42
key return
key cmd+l
type Z91
key return
type =Z90*2
key return
key cmd+s
wait 2
EOF
bounded 120 "$mac" "$out/edited.fods" --drive "$out/edit.drive" --out "$out/edited" \
    > "$out/edit.txt" || fail "the editing drive failed: $(cat "$out/edit.txt")"
"$grind" lint "$out/edited.fods" || fail "the saved document does not lint clean"
[ "$("$grind" sheet view "$out/edited.fods" Z90:Z91 | tr -d ' \r' | paste -sd, -)" = "42,84" ] \
    || fail "the saved document does not hold what was typed: $("$grind" sheet view "$out/edited.fods" Z90:Z91)"
# Typed in display syntax, stored in ODF's.
"$grind" sheet project "$out/edited.fods" | grep -F 'formula="=[.Z90]*2"' | grep 'cell Z91' > /dev/null \
    || fail "the formula was not stored as a formula"
say "   a typed number and formula are saved in place, lint clean, and project as typed"

# A cell still being typed is work like any other: saving, closing and quitting each keep it.
for way in s w q; do
    cp "$out/sample/sample.fods" "$out/typed-$way.fods"
    printf 'key cmd+l\ntype Z90\nkey return\ntype 43\nkey cmd+%s\nwait 2\n' "$way" > "$out/typed-$way.drive"
    bounded 120 "$mac" "$out/typed-$way.fods" --drive "$out/typed-$way.drive" --out "$out/typed-$way" \
        > "$out/typed-$way.txt" || fail "the drive that ends in cmd+$way failed: $(cat "$out/typed-$way.txt")"
    [ "$("$grind" sheet view "$out/typed-$way.fods" Z90 | tr -d ' \r')" = "43" ] \
        || fail "cmd+$way in the middle of typing lost the cell: $(cat "$out/typed-$way.txt")"
done
say "   a cell still being typed is kept by a save, a close and a quit"

# An imported workbook is untitled: editing it writes nothing beside it and nothing into it,
# autosave included.
workbook="xlsx/tests/data/sample.xlsx"
if [ -f "$workbook" ]; then
    cp "$workbook" "$out/imported.xlsx"
    source_sum="$(shasum "$out/imported.xlsx" | cut -d' ' -f1)"
    printf 'type 7\nkey return\nwait 8\n' > "$out/import.drive"
    bounded 120 "$mac" "$out/imported.xlsx" --drive "$out/import.drive" --out "$out/imported" \
        > /dev/null || fail "the drive that edits an imported workbook failed"
    [ "$(shasum "$out/imported.xlsx" | cut -d' ' -f1)" = "$source_sum" ] \
        || fail "an imported workbook was written to"
    [ ! -e "$out/imported.fods" ] || fail "an import was saved beside its workbook"
    say "   an edited import leaves its workbook alone"
fi

say "== the pasteboard"
# Copy in the application, and the job's own `pbpaste` shows the rectangle's input text, tab- and
# line-separated — cross-application interop, which `ui_win32` could not check under Wine.
# The sample's filter is cleared first: with rows hidden, Shift+↓ from A1 reaches row 3 and
# the rectangle would be a question about copying hidden rows rather than about the pasteboard.
cp "$out/sample/sample.fods" "$out/pasteboard.fods"
"$grind" sheet filter "$out/pasteboard.fods" --clear > /dev/null
printf 'key shift+right\nkey shift+down\nkey cmd+c\nwait 0.5\n' > "$out/copy.drive"
bounded 120 "$mac" "$out/pasteboard.fods" --drive "$out/copy.drive" --out "$out/copy" \
    > /dev/null || fail "the copy drive failed"
input() { "$grind" sheet get --input "$out/pasteboard.fods" "$1"; }
expected="$(printf '%s\t%s\n%s\t%s' "$(input A1)" "$(input B1)" "$(input A2)" "$(input B2)")"
[ "$(pbpaste)" = "$expected" ] || fail "pbpaste shows $(pbpaste | head -c 200), not the copied cells"
say "   a copy reaches the system pasteboard as the cells' tab-separated input text"

# `pbcopy` in the job, Paste in the application, and the cells hold it once saved.
printf 'pasted\tthere' | pbcopy
printf 'key cmd+l\ntype Z97\nkey return\nkey cmd+v\nkey cmd+s\nwait 2\n' > "$out/paste.drive"
bounded 120 "$mac" "$out/pasteboard.fods" --drive "$out/paste.drive" --out "$out/paste" \
    > /dev/null || fail "the paste drive failed"
[ "$(input Z97)" = "pasted" ] && [ "$(input AA97)" = "there" ] \
    || fail "the pasted text did not land in Z97:AA97: $(input Z97) / $(input AA97)"
say "   text from another application pastes as a rectangle of cells"

say "== the page"
# Every Writer document vendored in both forms, and the sample text document built through the
# CLI out of every feature it has — drawn twice in each appearance and opened in a window, as the
# spreadsheets were.
GRIND="$grind" examples/sample-text.sh "$out/sample-text" > /dev/null
for doc in text/tests/data/*.fodt text/tests/data/*.odt "$out/sample-text/sample.fodt"; do
    name="text-$(basename "$doc" | tr . -)"
    say "== $name"
    for look in light dark; do
        for n in 1 2; do
            frame="$out/$name-$look-$n.png"
            if [ "$look" = dark ]; then
                bounded 60 "$mac" "$doc" --render-to "$frame" --dark
            else
                bounded 60 "$mac" "$doc" --render-to "$frame"
            fi
            is_png "$frame" || fail "$frame is not a PNG"
        done
        cmp -s "$out/$name-$look-1.png" "$out/$name-$look-2.png" \
            || fail "$name: two $look renders of the same document differ"
        rm "$out/$name-$look-2.png"
    done
    if cmp -s "$out/$name-light-1.png" "$out/$name-dark-1.png"; then
        fail "$name: the dark frame is the light one — --dark reached nothing"
    fi
    say "   reproducible in both appearances, and the two differ"
    bounded 120 "$mac" "$doc" --drive "$drive" --out "$out/$name-window" \
        || fail "$name: the drive that opens it failed"
    is_png "$out/$name-window/window.png" || fail "$name: no snapshot of its window"
    say "   opened in a window, snapshot kept"
done

say "== typing on the page"
# `**bold**` typed a key at a time is read as it is typed (`App::type_markdown`), and `é` is
# composed the way a dead key composes it: marked, then committed. The transcript follows the
# caret, and the saved file has to project the result.
"$grind" text new "$out/typed.fodt" > /dev/null
cat > "$out/type.drive" <<'DRIVE'
type say **bold**
key space
mark ´
commit é
key cmd+s
wait 2
snap typed
DRIVE
bounded 120 "$mac" "$out/typed.fodt" --drive "$out/type.drive" --out "$out/typed" \
    > "$out/type.txt" || fail "the typing drive failed: $(cat "$out/type.txt")"
cat "$out/type.txt"
# `type` is one step, so the caret after it is past the eight characters left once the four
# markers have gone; the marked `´` puts the shown caret one further, and its commit leaves it
# there.
grep -q "^step 1: .*selection p1+8\$" "$out/type.txt" \
    || fail "after typing **bold** the caret is not at p1+8"
grep -q "^step 3: .*selection p1+10\$" "$out/type.txt" \
    || fail "with ´ marked the caret is not after it"
grep -q "^step 4: .*selection p1+10\$" "$out/type.txt" \
    || fail "after the commit the caret is not after é"
"$grind" lint "$out/typed.fodt" || fail "the typed document does not lint clean"
projected="$("$grind" text project "$out/typed.fodt" | grep '^p ')"
[ "$projected" = 'p "say **bold** é"' ] \
    || fail "the typed document projects as $projected, not as bold and accented"
say "   **bold** typed and é composed land in the file as bold and é"

say "== formatting"
# M7's: a label made bold with ⌘B, a currency's decimals stepped, a cell coloured and cleared
# and another coloured and kept — every one through the Format menu or its key, as a person
# would — then saved; the projection says what each cell carries.
"$grind" sheet new "$out/formatted.fods" > /dev/null
"$grind" sheet set "$out/formatted.fods" A1 Total > /dev/null
"$grind" sheet set "$out/formatted.fods" B2 1234.5 > /dev/null
"$grind" sheet set "$out/formatted.fods" C3 1 > /dev/null
"$grind" sheet set "$out/formatted.fods" D4 2 > /dev/null
cat > "$out/format.drive" <<'DRIVE'
key cmd+l
type A1
key return
key cmd+b
key cmd+l
type B2
key return
menu Format/Number/Currency
menu Format/Number/Increase Decimals
key cmd+l
type C3
key return
menu Format/Background Color/Yellow
menu Format/Clear Formatting
key cmd+l
type D4
key return
menu Format/Background Color/Yellow
snap formatted
key cmd+s
wait 2
DRIVE
bounded 120 "$mac" "$out/formatted.fods" --drive "$out/format.drive" --out "$out/formatted" \
    > "$out/format.txt" || fail "the formatting drive failed: $(cat "$out/format.txt")"
cat "$out/format.txt"
"$grind" lint "$out/formatted.fods" || fail "the formatted document does not lint clean"
"$grind" sheet project "$out/formatted.fods" > "$out/formatted.grind"
grep -q '^ *style A1 bold=#true$' "$out/formatted.grind" \
    || fail "A1 is not bold: $(cat "$out/formatted.grind")"
grep -q '^ *format B2 currency decimals=3' "$out/formatted.grind" \
    || fail "B2 is not a currency at three decimals: $(cat "$out/formatted.grind")"
grep -q '^ *style D4 background="#ffdc00"$' "$out/formatted.grind" \
    || fail "D4 is not yellow: $(cat "$out/formatted.grind")"
if grep -Eq '^ *(style|format) C3( |$)' "$out/formatted.grind"; then
    fail "C3 kept a style after Clear Formatting: $(cat "$out/formatted.grind")"
fi
say "   bold, a currency stepped, a cell coloured and cleared: the file says each"

# The page's Paragraph menu and ⌘I: a heading, and an italic word.
"$grind" text new "$out/headed.fodt" > /dev/null
cat > "$out/headed.drive" <<'DRIVE'
type Title
menu Format/Paragraph/Heading 1
key return
key cmd+i
type slanted
key cmd+s
wait 2
DRIVE
bounded 120 "$mac" "$out/headed.fodt" --drive "$out/headed.drive" --out "$out/headed" \
    > "$out/headed.txt" || fail "the paragraph drive failed: $(cat "$out/headed.txt")"
cat "$out/headed.txt"
projected="$("$grind" text project "$out/headed.fodt" | grep -E '^(h|p) ')"
[ "$projected" = "$(printf 'h 1 "Title"\np "*slanted*"')" ] \
    || fail "the page projects as $projected, not as a heading and an italic word"
say "   a heading from the Paragraph menu, and ⌘I then typing is italic"

# Format ▸ Paragraph ▸ Move Up: the caret's paragraph swapped with the one above, in one step.
"$grind" text new "$out/moved.fodt" > /dev/null
printf 'type one\nkey return\ntype two\nmenu Format/Paragraph/Move Up\nkey cmd+s\nwait 2\n' \
    > "$out/move.drive"
bounded 120 "$mac" "$out/moved.fodt" --drive "$out/move.drive" --out "$out/moved" \
    > "$out/move.txt" || fail "the move drive failed: $(cat "$out/move.txt")"
[ "$("$grind" text view "$out/moved.fodt" | paste -sd, -)" = "two,one" ] \
    || fail "Move Up did not swap the paragraphs: $("$grind" text view "$out/moved.fodt")"
say "   Move Up swaps the caret's paragraph with the one above"

# Insert ▸ Remove Link: a link typed as Markdown, the caret left at its end, and the menu item
# unlinks the whole of it (`App::link_span`). Link… itself asks in an alert, which a drive cannot
# answer.
"$grind" text new "$out/unlinked.fodt" > /dev/null
printf 'type see [the spec](https://example.org)\nmenu Insert/Remove Link\nkey cmd+s\nwait 2\n' \
    > "$out/unlink.drive"
bounded 120 "$mac" "$out/unlinked.fodt" --drive "$out/unlink.drive" --out "$out/unlinked" \
    > "$out/unlink.txt" || fail "the unlink drive failed: $(cat "$out/unlink.txt")"
[ "$("$grind" text view "$out/unlinked.fodt")" = "see the spec" ] \
    || fail "the typed link did not become text: $("$grind" text view "$out/unlinked.fodt")"
[ -z "$("$grind" text link "$out/unlinked.fodt" p1+7)" ] \
    || fail "Remove Link left a link: $("$grind" text link "$out/unlinked.fodt" p1+7)"
say "   a typed link, and Insert ▸ Remove Link takes it away"

say "== formula literacy, the sidebar and the overlays"
# M8's: `=SUM` offers SUM first and SUMIF after it; ↓ steps to SUMIF, ↑ steps back, and Tab
# takes SUM. The call is finished by hand and committed with Return, which the list never
# claims. Typed as far as `SUM` so the drive does not depend on which other functions begin
# with `SU`: it once pressed ↓ once from `=SU`, and SUBTOTAL arriving between SUBSTITUTE and
# SUM was enough to break it.
"$grind" sheet new "$out/assisted.fods" > /dev/null
cat > "$out/assist.drive" <<'DRIVE'
type =SUM
key down
key up
key tab
type 1;2)
key return
key cmd+s
wait 2
DRIVE
bounded 120 "$mac" "$out/assisted.fods" --drive "$out/assist.drive" --out "$out/assisted" \
    > "$out/assist.txt" || fail "the assist drive failed: $(cat "$out/assist.txt")"
cat "$out/assist.txt"
[ "$("$grind" sheet get --input "$out/assisted.fods" A1)" = "=SUM(1;2)" ] \
    || fail "Tab did not take SUM: A1 holds $("$grind" sheet get --input "$out/assisted.fods" A1)"
say "   =SUM, ↓ and ↑ step through the offers, Tab takes SUM, and Return commits the call"

# Point mode: with the caret where a reference could go, the arrows point at cells instead of
# committing, Shift grows the range, and typing the `)` ends pointing.
"$grind" sheet new "$out/pointed.fods" > /dev/null
cat > "$out/point.drive" <<'DRIVE'
type 1
key return
type 2
key return
type 3
key return
type =SUM(
key up
key shift+up
key shift+up
type )
key return
key cmd+s
wait 2
DRIVE
bounded 120 "$mac" "$out/pointed.fods" --drive "$out/point.drive" --out "$out/pointed" \
    > "$out/point.txt" || fail "the point drive failed: $(cat "$out/point.txt")"
cat "$out/point.txt"
[ "$("$grind" sheet get --input "$out/pointed.fods" A4)" = "=SUM(A1:A3)" ] \
    || fail "pointing did not write A1:A3: A4 holds $("$grind" sheet get --input "$out/pointed.fods" A4)"
say "   =SUM( and the arrows point at A1:A3"

# And by the mouse: a click while a formula wants a reference points at the clicked cell rather
# than moving the cursor away from the edit.
"$grind" sheet new "$out/clicked.fods" > /dev/null
"$grind" sheet set "$out/clicked.fods" A1 5 > /dev/null
printf 'key cmd+l\ntype A4\nkey return\ntype =SUM(\nclick 36,9\ntype )\nkey return\nkey cmd+s\nwait 2\n' \
    > "$out/click.drive"
bounded 120 "$mac" "$out/clicked.fods" --drive "$out/click.drive" --out "$out/clicked" \
    > "$out/click.txt" || fail "the click-point drive failed: $(cat "$out/click.txt")"
[ "$("$grind" sheet get --input "$out/clicked.fods" A4)" = "=SUM(A1)" ] \
    || fail "a click did not point at A1: A4 holds $("$grind" sheet get --input "$out/clicked.fods" A4)"
say "   a click while typing a formula points at the cell"

# View ▸ Freeze Rows and Columns at C3 keeps rows 1–2 and columns A–B where they are: far down
# and right, a click where B2 shows lands on B2, and one just past the freeze on a scrolled cell.
# The scrolled cell is typed into first: Return after the corner moves to B3, the first row that
# scrolls, and showing it scrolls back to the top.
"$grind" sheet new "$out/frozen.fods" > /dev/null
cat > "$out/freeze.drive" <<'EOF'
key cmd+l
type C3
key return
menu View/Freeze Rows and Columns
key cmd+l
type Z200
key return
wait 0.5
snap frozen
click 180,45
type scrolled
key return
click 108,27
type corner
key return
key cmd+s
wait 2
EOF
bounded 120 "$mac" "$out/frozen.fods" --drive "$out/freeze.drive" --out "$out/frozen" \
    > "$out/freeze.txt" || fail "the freeze drive failed: $(cat "$out/freeze.txt")"
"$grind" info "$out/frozen.fods" | grep -F 'frozen 2 rows 2 cols' > /dev/null \
    || fail "the freeze was not saved: $("$grind" info "$out/frozen.fods")"
[ "$("$grind" sheet get --input "$out/frozen.fods" B2)" = "corner" ] \
    || fail "a click on the frozen corner missed B2: $("$grind" sheet project "$out/frozen.fods" | grep corner)"
scrolled="$("$grind" sheet find "$out/frozen.fods" scrolled | sed -n 's/^[^.]*\.\([A-Z]*\)\([0-9]*\)\t.*/\1 \2/p')"
read -r column row <<< "${scrolled:-- 0}"
[ "$row" -ge 100 ] || fail "a click past the freeze landed on ${column}${row}, not far into the sheet"
say "   a freeze stays put while the sheet scrolls, and clicks land on what shows (${column}${row})"

# Insert ▸ Chart charts the table the cursor is in — read by the core, as `chart-add --from` reads
# it — and the chart is drawn: the frame after it differs from the one before.
"$grind" sheet new "$out/charted.fods" > /dev/null
for cell in "A1 Region" "B1 Sales" "A2 North" "B2 3" "A3 South" "B3 5"; do
    set -- $cell
    "$grind" sheet set "$out/charted.fods" "$1" "$2" > /dev/null
done
printf 'snap before\nmenu Insert/Chart\nwait 0.5\nsnap after\nkey cmd+s\nwait 2\n' \
    > "$out/chart.drive"
bounded 120 "$mac" "$out/charted.fods" --drive "$out/chart.drive" --out "$out/charted" \
    > "$out/chart.txt" || fail "the chart drive failed: $(cat "$out/chart.txt")"
"$grind" sheet chart-list "$out/charted.fods" | grep 'Sheet1.B2:Sheet1.B3' > /dev/null \
    || fail "Insert ▸ Chart did not chart B2:B3: $("$grind" sheet chart-list "$out/charted.fods")"
cmp -s "$out/charted/before.png" "$out/charted/after.png" \
    && fail "the inserted chart was not drawn"
say "   Insert ▸ Chart charts the table, and draws it"

# Edit ▸ Filter from A1 covers the table to the end of what the sheet uses, and its buttons are
# drawn in the headings.
cp "$out/charted.fods" "$out/filtered.fods"
"$grind" sheet chart-remove "$out/filtered.fods" 0 > /dev/null 2>&1 || true
printf 'snap before\nmenu Edit/Filter\nwait 0.5\nsnap after\nkey cmd+s\nwait 2\n' \
    > "$out/filter.drive"
bounded 120 "$mac" "$out/filtered.fods" --drive "$out/filter.drive" --out "$out/filtered" \
    > "$out/filter.txt" || fail "the filter drive failed: $(cat "$out/filter.txt")"
"$grind" sheet project "$out/filtered.fods" | grep 'filter .* A1:B3 ' > /dev/null \
    || fail "Edit ▸ Filter did not cover A1:B3: $("$grind" sheet project "$out/filtered.fods" | grep filter)"
cmp -s "$out/filtered/before.png" "$out/filtered/after.png" \
    && fail "the filter's buttons were not drawn"
say "   Edit ▸ Filter covers the table and draws its buttons"

# Edit ▸ Formula to Value keeps what a formula last calculated and drops the formula.
"$grind" sheet new "$out/valued.fods" > /dev/null
"$grind" sheet set "$out/valued.fods" A1 2 > /dev/null
"$grind" sheet set "$out/valued.fods" A2 '=[.A1]*3' > /dev/null
"$grind" sheet recalc "$out/valued.fods" > /dev/null
printf 'key cmd+l\ntype A2\nkey return\nmenu Edit/Formula to Value\nkey cmd+s\nwait 2\n' \
    > "$out/value.drive"
bounded 120 "$mac" "$out/valued.fods" --drive "$out/value.drive" --out "$out/valued" \
    > "$out/value.txt" || fail "the value drive failed: $(cat "$out/value.txt")"
[ "$("$grind" sheet get --input "$out/valued.fods" A2)" = "6" ] \
    || fail "Formula to Value did not keep 6: A2 holds $("$grind" sheet get --input "$out/valued.fods" A2)"
say "   Edit ▸ Formula to Value keeps the value and drops the formula"

# Edit ▸ Fill ▸ Across Selection copies the active cell into the selection, references shifted.
"$grind" sheet new "$out/filled.fods" > /dev/null
for cell in "A1 1" "A2 2" "A3 3" "B1 =[.A1]*2"; do
    set -- $cell
    "$grind" sheet set "$out/filled.fods" "$1" "$2" > /dev/null
done
# Grown from B1 with Shift+Down, so the anchor is B1: a go-to range puts the anchor at its far end.
printf 'key cmd+l\ntype B1\nkey return\nkey shift+down\nkey shift+down\nmenu Edit/Fill/Across Selection\nkey cmd+s\nwait 2\n' \
    > "$out/fill.drive"
bounded 120 "$mac" "$out/filled.fods" --drive "$out/fill.drive" --out "$out/filled" \
    > "$out/fill.txt" || fail "the fill drive failed: $(cat "$out/fill.txt")"
[ "$("$grind" sheet get --input "$out/filled.fods" B3)" = "=A3*2" ] \
    || fail "Fill Across Selection did not shift into B3: $("$grind" sheet get --input "$out/filled.fods" B3)"
say "   Edit ▸ Fill ▸ Across Selection shifts the formula into every cell"

# Every Problems row jumps: a formula on a second sheet reading an empty cell is a finding at
# Data.C3, and choosing its row from the first sheet lands the selection there.
"$grind" sheet new "$out/problems.fods" > /dev/null
"$grind" sheet add "$out/problems.fods" Data > /dev/null
"$grind" sheet set "$out/problems.fods" 'Data.C3' '=[.Z99]*2' > /dev/null
"$grind" lint "$out/problems.fods" | grep 'Data.C3' > /dev/null \
    || fail "the fixture has no finding at Data.C3: $("$grind" lint "$out/problems.fods")"
printf 'sidebar Data.C3\nwait 0.5\nsnap problems\n' > "$out/problems.drive"
bounded 120 "$mac" "$out/problems.fods" --drive "$out/problems.drive" --out "$out/problems" \
    > "$out/problems.txt" || fail "the Problems drive failed: $(cat "$out/problems.txt")"
cat "$out/problems.txt"
grep -q '^step 1: .*selection C3$' "$out/problems.txt" \
    || fail "choosing the finding did not land on Data.C3"
say "   a Problems row jumps to its cell, on another sheet"

# With every overlay on and the source pane open, a save is the bytes that were read: nothing
# a view mode shows is ever written.
cp "$out/sample/sample.fods" "$out/overlaid.fods"
before="$(shasum "$out/overlaid.fods" | cut -d' ' -f1)"
cat > "$out/overlays.drive" <<'DRIVE'
menu View/Cell Roles
menu View/Names
menu View/Show Source
menu View/Friendly Formulas
wait 0.5
snap overlays
key cmd+s
wait 2
DRIVE
bounded 120 "$mac" "$out/overlaid.fods" --drive "$out/overlays.drive" --out "$out/overlays" \
    > "$out/overlays.txt" || fail "the overlays drive failed: $(cat "$out/overlays.txt")"
[ "$(shasum "$out/overlaid.fods" | cut -d' ' -f1)" = "$before" ] \
    || fail "a save with every overlay on changed the document"
say "   every overlay on and the source open, a save writes the bytes that were read"

say "== the welcome window"
# M9's: with nothing named, --render-to draws the welcome window — twice in each appearance, the
# same bytes, and the two appearances different.
for look in light dark; do
    for n in 1 2; do
        frame="$out/welcome-$look-$n.png"
        if [ "$look" = dark ]; then
            bounded 60 "$mac" --render-to "$frame" --dark
        else
            bounded 60 "$mac" --render-to "$frame"
        fi
        is_png "$frame" || fail "$frame is not a PNG"
    done
    cmp -s "$out/welcome-$look-1.png" "$out/welcome-$look-2.png" \
        || fail "two $look renders of the welcome window differ"
done
cmp -s "$out/welcome-light-1.png" "$out/welcome-dark-1.png" \
    && fail "the welcome window's dark frame is its light one"
say "   the welcome window renders reproducibly in both appearances"

say "== a long recalculation"
# What is typed while a worker recalculates waits for it, is stored in order and starts the next one,
# and a save has the result.
cp ui_win32/drive/recalc.fods "$out/recalc.fods"
printf 'meanwhile 22 33\ntype 11\nkey return\nwait 12\nsnap done\nkey cmd+s\nwait 2\n' > "$out/recalc.drive"
bounded 120 "$mac" "$out/recalc.fods" --drive "$out/recalc.drive" --out "$out/recalc" \
    > "$out/recalc.txt" || fail "the drive that recalculates failed: $(cat "$out/recalc.txt")"
grep '^recalculated:' "$out/recalc.txt" || fail "nothing was recalculated on a worker: $(cat "$out/recalc.txt")"
grep '^recalculated:.* [1-9][0-9]* held$' "$out/recalc.txt" > /dev/null \
    || fail "nothing typed during a recalculation waited for it: $(cat "$out/recalc.txt")"
for value in 11 22 33 100066; do
    grep -F "office:value=\"$value\"" "$out/recalc.fods" > /dev/null \
        || fail "the saved spreadsheet does not have $value: $(cat "$out/recalc.txt")"
done
stall="$(sed -n 's/^recalculated:.*without an answer \([0-9]*\) ms.*/\1/p' "$out/recalc.txt" | sort -n | tail -n 1)"
# 90 to 270 ms on the runners; with anything of the recalculation on the drawing thread, 436 to 630 ms.
[ "$stall" -lt 500 ] || fail "the windows gave no answer for $stall ms during a recalculation"
say "   the windows answer while a sheet is recalculated, and what is typed meanwhile is stored after it"

say "== a large file"
# Read on a worker, so the windows answer meanwhile, a small window says so, and its Cancel leaves
# everything as it was. The document already open is the one the drive was started with. A CSV of more
# than 1,048,576 cells is refused.
awk 'BEGIN { for (i = 1; i <= 200000; i++) printf "%d,item %d,%d.5,%d,%d\n", i, i, i * 3, i % 7, i % 11 }' \
    > "$out/big.csv"
printf 'open %s\ngiveup %s\nopen %s\nopen %s\n' "$out/big.csv" "$out/big.csv" "$out/small.fods" \
    "$out/small.fods" > "$out/big.drive"
"$grind" sheet new "$out/small.fods" > /dev/null
bounded 240 "$mac" "$out/sample/sample.fods" --drive "$out/big.drive" --out "$out/big" \
    > "$out/big.txt" || fail "the drive that opens a large file failed: $(cat "$out/big.txt")"
grep '^open:' "$out/big.txt"
opened() {
    grep '^open:' "$out/big.txt" | sed -n "$1p" | grep "$2" > /dev/null \
        || fail "$3: $(cat "$out/big.txt")"
}
opened 1 'said so true, documents 1 then 2$' "the large file did not open with a window saying so"
opened 2 'said so true, documents 2 then 2$' "Cancel did not give the large file up"
opened 3 'documents 2 then 3$' "a small file did not open"
opened 4 'documents 3 then 3$' "a file that was open was opened a second time"
stall="$(sed -n 's/^open: .*without an answer \([0-9]*\) ms reading.*/\1/p' "$out/big.txt" | sed -n 1p)"
# 180 to 540 ms on runners short of processors; read on the drawing thread it would be all of the two to four seconds.
[ "$stall" -lt 1000 ] || fail "the windows gave no answer for $stall ms while a large file was read"
say "   the windows answer while a large file is read, and Cancel gives it up"

say "== the accessibility floor"
# Decision 10's floor, read back in-process: the page is a text area whose value is the document
# and whose selected range follows the caret; a move on the grid announces where it went.
"$grind" text new "$out/spoken.fodt" > /dev/null
printf 'type hello\nkey left\na11y\n' > "$out/spoken.drive"
bounded 120 "$mac" "$out/spoken.fodt" --drive "$out/spoken.drive" --out "$out/spoken" \
    > "$out/spoken.txt" || fail "the page's accessibility drive failed: $(cat "$out/spoken.txt")"
cat "$out/spoken.txt"
grep -q '^a11y: role "AXTextArea", value "hello", selected 4+0, line 0' "$out/spoken.txt" \
    || fail "the page does not say it is a text area holding hello with the caret at 4"
"$grind" sheet new "$out/spoken.fods" > /dev/null
"$grind" sheet set "$out/spoken.fods" B1 42 > /dev/null
printf 'key right\na11y\n' > "$out/announced.drive"
bounded 120 "$mac" "$out/spoken.fods" --drive "$out/announced.drive" --out "$out/announced" \
    > "$out/announced.txt" || fail "the grid's accessibility drive failed: $(cat "$out/announced.txt")"
cat "$out/announced.txt"
grep -q 'announced "B1, 42"' "$out/announced.txt" \
    || fail "a move to B1 did not announce B1 and what it shows"
grep -q '^a11y: table "Sheet1" of .*, at "B1, 42", drawn true, among them true' "$out/announced.txt" \
    || fail "a screen reader does not find B1 among the cells of the table"
say "   the page reads as a text area, the grid as a table of its cells, and a move on the grid is announced"
