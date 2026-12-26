#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later

# wasi-smoke.sh <grind.wasm>
#
# Runs the command line as a WASI component (`doc/wasi.md`) under the `wasmtime` on PATH: saving,
# importing and exporting in a folder it was given, exit statuses, what it refuses, what it cannot
# reach, and then the two sample scripts, which between them run nearly every verb.
set -euo pipefail

wasm="$(realpath "${1:?usage: wasi-smoke.sh <grind.wasm>}")"
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "${work:?}"' EXIT
mkdir "$work/in" "$work/home" "$work/samples"

# Compiled once here rather than looked up in Wasmtime's cache by each of hundreds of runs.
wasmtime compile -o "$work/grind.cwasm" "$wasm"

failed=0
bad() { echo "::error::wasi: $*"; failed=1; }

# grind, given the folder $work/in and nothing else.
grind() { (cd "$work/in" && wasmtime run --allow-precompiled --dir . "$work/grind.cwasm" "$@"); }

# expect <status> <text its output holds> <argument…>
expect() {
    local want="$1" text="$2" said status=0
    shift 2
    said="$(grind "$@" 2>&1)" || status=$?
    if [ "$status" != "$want" ] || ! grep -qF -- "$text" <<< "$said"; then
        bad "grind $*: exit $status, not $want with \"$text\": $said"
    fi
}

cp "$repo/xlsx/tests/data/corpus/hostile/many-parts.xlsx" "$work/in/book.xlsx"
cp "$(find "$repo/docx/tests/data" -name '*.docx' | sort | head -n1)" "$work/in/letter.docx"
echo 'secret' > "$work/outside.txt"
# One that a run killed before its rename would leave behind.
touch "$work/in/.book.ods.grind-0-0.tmp"

expect 0 'release build' --version
expect 0 'book.ods' sheet new book.ods
expect 0 'Typing in A1' sheet set book.ods A1 21
expect 0 'Typing in A2' sheet set book.ods A2 '=[.A1]*2'
expect 0 '42' sheet get book.ods A2
expect 0 'imported.fods' sheet import book.xlsx imported.fods
expect 0 'letter.fodt' text import letter.docx letter.fodt
expect 0 'letter.pdf' text export-pdf letter.fodt letter.pdf
[ "$(head -c5 "$work/in/letter.pdf")" = '%PDF-' ] || bad 'letter.pdf is not a PDF'

expect 1 'nope' sheet get book.ods nope.A1
expect 2 'unrecognized subcommand' bogus
expect 3 'cannot read' info missing.ods
sed 's/^fn test_the_totals_add_up(d) {/&throw "no";/' "$repo/examples/budget.rhai" > "$work/in/fails.rhai"
expect 4 '3 passed, 1 failed' test fails.rhai

expect 1 'needs threads' serve .
expect 1 'needs threads' lsp
mkdir -p "$work/in/project/.git"
expect 0 'git could not be run' init project

expect 3 'cannot read' info ../outside.txt
expect 3 'cannot read' info "$work/outside.txt"
expect 3 '' text import-md ../outside.txt stolen.fodt
[ ! -e "$work/in/stolen.fodt" ] || bad 'a file outside the folder was read'
expect 1 '' sheet new ../escaped.ods
[ ! -e "$work/escaped.ods" ] || bad 'a file outside the folder was written'

expect 1 'no home directory' settings set spelling.spreadsheet off
left="$(find "$work/in" -name '*.tmp' ! -name '.book.ods.grind-0-0.tmp')"
[ -z "$left" ] || bad "temporaries left behind: $left"

# The samples. A folder is granted under a name one level deep, which `grind build` needs
# (`doc/wasi.md`), so the paths the scripts pass are written in those names.
cat > "$work/grind" <<SCRIPT
#!/usr/bin/env bash
args=("\${@//"$repo"//grind}")
args=("\${args[@]//"$work/samples"//samples}")
# The sample's own settings; a runner's are in a folder the component is not given.
config=()
case "\${XDG_CONFIG_HOME:-}" in
    "$work/samples"/*) config=(--env "XDG_CONFIG_HOME=/samples\${XDG_CONFIG_HOME#"$work/samples"}") ;;
esac
exec wasmtime run --allow-precompiled --dir "$repo::/grind" \\
    --dir "$work/samples::/samples" --dir "$work/home::/home" --env HOME=/home \\
    --env "GRIND_LOCALE=\${GRIND_LOCALE:-}" --env "GRIND_SPELLING_TEXT=\${GRIND_SPELLING_TEXT:-}" \\
    "\${config[@]}" "$work/grind.cwasm" "\${args[@]}"
SCRIPT
chmod +x "$work/grind"
for sample in sheet text; do
    if ! GRIND="$work/grind" "$repo/examples/sample-$sample.sh" "$work/samples/$sample" > "$work/$sample.log" 2>&1; then
        tail -n 20 "$work/$sample.log"
        bad "examples/sample-$sample.sh failed"
    fi
done
[ -z "${KEEP:-}" ] || cp -r "$work/samples" "$KEEP"

# The wrapper people run it with, given this build.
wrapped() { (cd "$work/in" && "$repo/scripts/grind-wasi" --wasm "$wasm" "$@"); }
wrapped sheet get book.ods A2 | grep -q 42 || bad 'grind-wasi: the current folder is not granted'
wrapped --no-cwd -v "$work/in:/docs" sheet get /docs/book.ods A2 | grep -q 42 || bad 'grind-wasi: -v'
wrapped --home "$work/wrapper-home" settings set locale de-DE > "$work/wrapper.log" || bad 'grind-wasi: --home'
[ -n "$(find "$work/wrapper-home" -type f)" ] || bad 'grind-wasi: --home kept no settings'
status=0
wrapped --no-cwd info book.ods 2> "$work/wrapper.log" || status=$?
[ "$status" = 3 ] || bad "grind-wasi: exit $status, not 3, for a folder that is not granted"
status=0
wrapped --timeout 0.001 info book.ods > "$work/wrapper.log" 2>&1 || status=$?
[ "$status" = 134 ] || bad "grind-wasi: exit $status, not 134, for a run past its --timeout"
wrapped --timeout 60 --memory 64 sheet get book.ods A2 | grep -q 42 || bad 'grind-wasi: limits stop an ordinary run'

# An inbox from strangers: a good document, a damaged one and one that needs more than its share.
inbox=$work/inbox
mkdir -p "$inbox"
cp "$repo/docx/tests/data/generated.docx" "$inbox/letter.docx"
head -c 900 "$inbox/letter.docx" > "$inbox/damaged.docx"
cp "$repo/xlsx/tests/data/corpus/scale/large-sheet.xlsx" "$inbox/large.xlsx"
printf '#!/bin/sh\nexec "%s" --wasm "%s" "$@"\n' "$repo/scripts/grind-wasi" "$wasm" > "$work/grind-wasi"
chmod +x "$work/grind-wasi"
status=0
GRIND_WASI=$work/grind-wasi MEMORY=100 "$repo/examples/headless/batch.sh" "$inbox" "$work/results" \
    > "$work/batch.log" 2>&1 || status=$?
[ "$status" = 1 ] && [ -s "$work/results/letter.docx.pdf" ] && [ -s "$work/results/letter.docx.json" ] \
    && grep -q '^1 converted' "$work/batch.log" && grep -q 'failed: damaged.docx' "$work/batch.log" \
    && grep -q 'failed: large.xlsx: exit status 134' "$work/batch.log" || {
    cat "$work/batch.log"
    bad "examples/headless/batch.sh: exit $status, not 1 with one document converted and two listed"
}

# The same documents, uploaded one after another to the service, and what it refuses before it starts
# grind. Port 0 is any free one, and the service prints which.
GRIND_WASI=$work/grind-wasi MEMORY=100 MAX_UPLOAD=30 "$repo/examples/headless/service.py" 0 \
    > "$work/service.log" 2>&1 &
service=$!
trap 'kill "$service" 2> /dev/null || true; rm -rf "${work:?}"' EXIT
for _ in $(seq 50); do
    address=$(grep -m 1 -o 'http://[0-9.:]*/' "$work/service.log") && break
    sleep 0.2
done
# upload <status> <file> [name]
upload() {
    local status
    status=$(curl -s -o "$work/answer" -w '%{http_code}' --data-binary "@$2" "$address${3:-${2##*/}}") || true
    [ "$status" = "$1" ] || bad "examples/headless/service.py: $status, not $1, for ${3:-$2}: $(head -c 200 "$work/answer")"
}
upload 200 "$inbox/letter.docx"
[ "$(head -c5 "$work/answer")" = '%PDF-' ] || bad 'examples/headless/service.py: the answer is not a PDF'
upload 422 "$inbox/damaged.docx"
upload 422 "$inbox/large.xlsx"
upload 415 "$inbox/letter.docx" letter.exe
head -c 31457281 /dev/zero > "$work/huge.docx"
upload 413 "$work/huge.docx"
upload 200 "$repo/text/tests/data/numbered-list.fodt"
kill "$service"

# The pull request workflow's own last step, taken out of the sample, over a pull request that adds a
# good document, a damaged one, a link and a file that is no document.
sample=$repo/examples/headless/pull-request.yml
sed '1,/name: Check each document/d; /^ *run: |$/d; s/^ \{10\}//' "$sample" > "$work/check.sh"
request=$work/request
mkdir -p "$request" "$work/runner"
(
    cd "$request"
    git init -q
    commit() { git add -A && git -c user.name=t -c user.email=t@example.org commit -q -m "$1"; }
    echo before > notes.txt && commit before
    cp "$inbox/letter.docx" "$inbox/damaged.docx" .
    cp "$repo/text/tests/data/numbered-list.fodt" "a list.fodt"
    ln -s /etc/passwd link.fods
    echo after > notes.txt && commit after
)
asked() { (cd "$request" && RUNNER_TEMP="$work/runner" GRIND_WASM="$wasm" bash -e "$work/check.sh") > "$work/check.log" 2>&1; }
status=0
asked || status=$?
[ "$status" = 1 ] && [ "$(grep -c '^== ' "$work/check.log")" = 4 ] && [ "$(grep -c '^exit status' "$work/check.log")" = 1 ] \
    && [ "$(grep -c '^not a file' "$work/check.log")" = 1 ] || {
    cat "$work/check.log"
    bad "examples/headless/pull-request.yml: exit $status, not 1 with one document and one link refused"
}
(cd "$request" && git rm -q damaged.docx link.fods && git -c user.name=t -c user.email=t@example.org commit -q --amend -m after)
asked || { cat "$work/check.log"; bad 'examples/headless/pull-request.yml: refuses two good documents'; }

[ "$failed" = 0 ] && echo "wasi: all checks passed"
exit "$failed"
