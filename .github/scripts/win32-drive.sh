#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Play each script of ui_win32/drive/ into the real window, and hold the file it saved to what the
# script typed (doc/windows-shell.md, "The drive").
#
#   .github/scripts/win32-drive.sh EXE OUT
#   RUN=wine COPIES=… .github/scripts/win32-drive.sh EXE OUT       # on Linux, with DISPLAY set
#
# OUT gets a folder per script: its pictures, what it said, and the document. Wine takes no
# settings folder from here: COPIES is its own, <prefix>/drive_c/users/<name>/AppData/Local/grind.

set -euo pipefail

[ $# = 2 ] || { echo "usage: $0 EXE OUT" >&2; exit 2; }
exe=$1
mkdir -p "$2"
out=$(cd "$2" && pwd)
here=$(cd "$(dirname "$0")/../.." && pwd)
failed=0

# play NAME SCRIPT [DOCUMENT]: the script in NAME's folder, with the settings and recovery copies there
play() {
    local dir=$out/$1 script=$here/ui_win32/drive/$2.drive
    mkdir -p "$dir"
    # shellcheck disable=SC2086 # RUN is a command with its arguments
    if APPDATA=$dir/settings LOCALAPPDATA=$dir/settings timeout 180 ${RUN:-} "$exe" "${@:3}" \
        --drive "$script" --out "$dir" > "$dir/$2.txt" 2>&1; then
        echo "$1: $2 played"
    else
        echo "$1: $2 failed ($?)"
        failed=1
        cat "$dir/$2.txt"
    fi
}

# drive SCRIPT DOCUMENT: the script over a copy of the document
drive() {
    mkdir -p "$out/$1"
    cp "$here/ui_win32/drive/$2" "$out/$1/$2"
    play "$1" "$1" "$out/$1/$2"
}

# copies NAME COUNT: how many recovery copies there are
copies() {
    local found
    found=$(find "${COPIES:-$out/$1/settings}" -name '*.copy' | wc -l)
    if [ "$found" != "$2" ]; then
        echo "$1: $found recovery copies, not $2"
        failed=1
    fi
}

# holds SCRIPT DOCUMENT TEXT: the saved document has this in it
holds() {
    if ! grep -qF -- "$3" "$out/$1/$2"; then
        echo "$1: $2 does not have $3"
        failed=1
    fi
}

# told SCRIPT TEXT: a screen reader finds this
told() {
    if ! grep '^a11y: ' "$out/$1/$1.txt" | grep -F -- "$2" > /dev/null; then
        echo "$1: a screen reader does not find $2"
        failed=1
    fi
}

# saved SCRIPT: the title's `*` is gone at the end
saved() {
    if ! tail -n 1 "$out/$1/$1.txt" | grep -qF 'window "empty.'; then
        echo "$1: the window still says its document is changed"
        failed=1
    fi
}

# answers SCRIPT MS: what was typed during a recalculation was held, and the window answered within MS
answers() {
    local said
    said=$(grep '^recalculated: ' "$out/$1/$1.txt" || true)
    if ! grep -q ' [1-9][0-9]* held' <<< "$said"; then
        echo "$1: nothing was typed during a recalculation: $said"
        failed=1
    fi
    if ! awk -v most="$2" '$7 > most { exit 1 }' <<< "$said"; then
        echo "$1: the window went more than $2 ms without an answer: $said"
        failed=1
    fi
}

drive sheet empty.fods
saved sheet
for value in 11 22 33 44 55; do
    holds sheet empty.fods "office:value=\"$value\""
done
holds sheet empty.fods 'positive-color="#2f9e8f"'
# Wine's UI Automation waits for itself now and then, and does not say what a cell is.
if [ -z "${RUN:-}" ]; then
    drive a11y empty.fods
    told a11y 'at "B3"'
    told a11y 'at "B2"'
    told a11y 'value "84", column "B, Amount", row "3", about "formula", 1 selected'
    told a11y 'value "42", column "B, Amount", row "2", about "", 1 selected'
fi
drive dates empty.fods
saved dates
# 2026-03-11 and 2028-04-18.
holds dates empty.fods 'office:value="46092"'
holds dates empty.fods 'office:value="46861"'
holds dates empty.fods 'table:formula="=TODAY()-DATE('
drive close empty.fods
holds close empty.fods 'office:value="67"'
drive menus empty.fods
saved menus
holds menus empty.fods 'still here'
drive recalc recalc.fods
for value in 11 22 33 44 100110; do
    holds recalc recalc.fods "office:value=\"$value\""
done
answers recalc 500
drive text empty.fodt
saved text
holds text empty.fodt 'First words'
holds text empty.fodt 'second'
holds text empty.fodt 'fo:font-weight="bold"'

# A program that ends with unsaved work offers it: a text in a window that starts empty, a sheet on the
# file itself.
mkdir -p "$out/crash"
cp "$here"/ui_win32/drive/empty.fod[st] "$out/crash/"
play crash crash "$out/crash/empty.fodt"
copies crash 1
play crash recover
holds crash empty.fodt '>77<'
copies crash 0
play crash crash "$out/crash/empty.fods"
play crash recover "$out/crash/empty.fods"
holds crash empty.fods 'office:value="77"'
copies crash 0
play crash crash "$out/crash/empty.fods"
play crash discard
copies crash 0

exit $failed
