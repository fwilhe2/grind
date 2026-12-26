#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: MIT
#
# Convert a folder of documents from people you do not know. Each becomes a PDF and a JSON file
# that says what it is, and a spreadsheet's first sheet a CSV file as well.
#
#   examples/headless/batch.sh INBOX RESULTS
#   TIMEOUT=10 MEMORY=256 examples/headless/batch.sh INBOX RESULTS     # seconds, megabytes
#   GRIND_WASI=./grind-wasi examples/headless/batch.sh INBOX RESULTS   # when it is not on PATH
#
# Every document is copied into a folder of its own, and `grind-wasi` lets grind see that folder
# and nothing else: not the other documents, the results or the network. One that fails or runs
# into a limit is listed at the end, the others are still converted, and the exit status is 1.
#
# The sandbox protects this computer. What a result says is still what a stranger wrote: do not
# run it, and do not paste it into a command.

set -euo pipefail

[ $# = 2 ] || { sed -n '6,11s/^# \{0,1\}//p' "$0" >&2; exit 2; }
inbox=$1
mkdir -p "$2"
results=$(cd "$2" && pwd)
grind=$(command -v "${GRIND_WASI:-grind-wasi}") || { echo "grind-wasi is not on PATH" >&2; exit 2; }
grind=$(cd "$(dirname "$grind")" && pwd)/$(basename "$grind")

box=
trap 'rm -rf "$box"' EXIT

# grind, seeing only `$box/docs`. What it prints is kept beside that folder, where nothing inside the
# sandbox can put a link for this script to write through. It gets nothing to read from here: the time limit does not stop a
# run that is waiting for input.
sandboxed() {
    (cd "$box/docs" && "$grind" --timeout "${TIMEOUT:-60}" --memory "${MEMORY:-1024}" "$@" \
        < /dev/null 2> ../error)
}

# The document is `in.EXTENSION`, whatever it was called: a name can look like an option.
convert() {
    local extension=$1 kind=text document=in.$1
    case $extension in
        ods | fods | xlsx) kind=sheet ;;
    esac
    case $extension in
        docx) document=out.fodt && sandboxed text import "in.docx" "$document" > /dev/null || return ;;
        xlsx) document=out.fods && sandboxed sheet import "in.xlsx" "$document" > /dev/null || return ;;
    esac
    sandboxed --format json info "$document" > "$box/out.json" || return
    sandboxed "$kind" export-pdf "$document" out.pdf > /dev/null || return
    if [ "$kind" = sheet ]; then
        sandboxed sheet export-csv "$document" > "$box/out.csv" || return
    fi
}

done=0
failed=()
for file in "$inbox"/*; do
    name=${file##*/}
    extension=$(printf %s "${name##*.}" | tr '[:upper:]' '[:lower:]')
    case $extension in
        docx | odt | fodt | xlsx | ods | fods) ;;
        *) failed+=("$name: not a kind of document this converts") && continue ;;
    esac
    # A link could name any file on this computer.
    if [ -L "$file" ] || [ ! -f "$file" ]; then
        failed+=("$name: not a file") && continue
    fi
    box=$(mktemp -d)
    mkdir "$box/docs"
    cp -- "$file" "$box/docs/in.$extension"
    status=0
    convert "$extension" || status=$?
    if [ "$status" = 0 ]; then
        for result in "$box"/docs/out.pdf "$box"/out.*; do
            if [ -f "$result" ] && [ ! -L "$result" ]; then
                mv -- "$result" "$results/$name.${result##*.}"
            fi
        done
        done=$((done + 1))
    elif [ "$status" = 134 ]; then
        failed+=("$name: exit status 134, stopped by a limit or crashed")
    else
        failed+=("$name: exit status $status, $(grep -m 1 . "$box/error" | tr -d '[:cntrl:]')")
    fi
    rm -rf "$box"
done

echo "$done converted into $results"
[ ${#failed[@]} = 0 ] || { printf 'failed: %s\n' "${failed[@]}" >&2; exit 1; }
