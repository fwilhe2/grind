#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Play each script of ui_win32/drive/ into the real window, and hold the file it saved to what the
# script typed (doc/windows-shell.md, "The drive").
#
#   .github/scripts/win32-drive.sh EXE OUT
#   RUN=wine .github/scripts/win32-drive.sh EXE OUT       # on Linux, with DISPLAY set
#
# OUT gets a folder per script: its pictures, what it said, and the document.

set -euo pipefail

[ $# = 2 ] || { echo "usage: $0 EXE OUT" >&2; exit 2; }
exe=$1
mkdir -p "$2"
out=$(cd "$2" && pwd)
here=$(cd "$(dirname "$0")/../.." && pwd)
# Settings and recent files of its own, not those of whoever runs this.
export APPDATA=$out/settings LOCALAPPDATA=$out/settings
failed=0

# drive SCRIPT DOCUMENT
drive() {
    local dir=$out/$1
    mkdir -p "$dir"
    cp "$here/ui_win32/drive/$2" "$dir/$2"
    # shellcheck disable=SC2086 # RUN is a command with its arguments
    if timeout 180 ${RUN:-} "$exe" "$dir/$2" --drive "$here/ui_win32/drive/$1.drive" --out "$dir" \
        > "$dir/transcript.txt" 2>&1; then
        echo "$1: played"
    else
        echo "$1: failed ($?)"
        failed=1
        cat "$dir/transcript.txt"
    fi
}

# holds SCRIPT DOCUMENT TEXT: the saved document has this in it
holds() {
    if ! grep -qF -- "$3" "$out/$1/$2"; then
        echo "$1: $2 does not have $3"
        failed=1
    fi
}

# saved SCRIPT: the title's `*` is gone at the end
saved() {
    if ! tail -n 1 "$out/$1/transcript.txt" | grep -qF 'window "empty.'; then
        echo "$1: the window still says its document is changed"
        failed=1
    fi
}

drive sheet empty.fods
saved sheet
for value in 11 22 33 44 55; do
    holds sheet empty.fods "office:value=\"$value\""
done
drive close empty.fods
holds close empty.fods 'office:value="67"'
drive menus empty.fods
saved menus
holds menus empty.fods 'still here'
drive text empty.fodt
saved text
holds text empty.fodt 'First words'
holds text empty.fodt 'second'
holds text empty.fodt 'fo:font-weight="bold"'

exit $failed
