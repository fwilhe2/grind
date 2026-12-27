#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: MIT
#
# Convert a folder of your own documents, the folders in it included. Each becomes a PDF, and a
# spreadsheet's first sheet a CSV file as well: `letters/may.docx` is `letters/may.docx.pdf` in RESULTS.
#
#   examples/headless/convert.sh DOCUMENTS RESULTS                         # the grind on PATH
#   CONTAINER=docker examples/headless/convert.sh DOCUMENTS RESULTS        # or podman; nothing to install
#   CONTAINER=docker IMAGE=ghcr.io/fwilhe2/grind:X.Y.Z examples/headless/convert.sh DOCUMENTS RESULTS
#
# A document that cannot be converted is listed at the end, the others are still converted, and the
# exit status is 1. What an Excel or a Word file loses on the way is a warning; add `--strict` to the
# `grind` commands below to make it a failure. Those files need a grind newer than 0.10.0.
#
# This is for documents you trust. For other people's there is `batch.sh`, which runs grind in a sandbox.

set -euo pipefail

[ $# = 2 ] || { sed -n '6,11s/^# \{0,1\}//p' "$0" >&2; exit 2; }
documents=$(cd -- "$1" && pwd)
mkdir -p -- "$2"
results=$(cd -- "$2" && pwd)

# grind, with the folders where it finds them. In a container they are /in, which it can only read,
# and /out, and there is no network.
case ${CONTAINER:-} in
    '')
        from=$documents to=$results
        run() { grind "$@"; }
        command -v grind > /dev/null || { echo "grind is not on PATH" >&2; exit 2; }
        ;;
    docker | podman)
        from=/in to=/out
        # Docker writes as root unless told who you are. In Podman, and in Docker without root, root is you.
        user=(--user "$(id -u):$(id -g)")
        if [ "$CONTAINER" = podman ] || [[ $(docker info -f '{{.SecurityOptions}}') = *rootless* ]]; then
            user=()
        fi
        run() {
            # Without `label=disable`, SELinux keeps the container out of both folders.
            "$CONTAINER" run --rm --network none --security-opt label=disable ${user[@]+"${user[@]}"} \
                -v "$documents:/in:ro" -v "$results:/out" "${IMAGE:-ghcr.io/fwilhe2/grind}" "$@"
        }
        ;;
    *) echo "CONTAINER is docker or podman" >&2; exit 2 ;;
esac

# convert text|sheet NAME
convert() {
    run "$1" export-pdf "$from/$2" "$to/$2.pdf" > /dev/null || return
    if [ "$1" = sheet ]; then
        run sheet export-csv "$from/$2" --out "$to/$2.csv" > /dev/null || return
    fi
}

list=$(mktemp)
trap 'rm -f "$list"' EXIT
find "$documents" -type f -print0 > "$list"

shopt -s nocasematch
done=0
failed=()
while IFS= read -r -d '' file; do
    name=${file#"$documents"/}
    case ${name##*/} in
        # What Word and Excel leave beside a document that is open.
        '~$'*) continue ;;
        *.odt | *.fodt | *.docx) kind=text ;;
        *.ods | *.fods | *.xlsx) kind=sheet ;;
        *) continue ;;
    esac
    mkdir -p -- "$(dirname -- "$results/$name")"
    if convert "$kind" "$name" < /dev/null; then
        done=$((done + 1))
    else
        failed+=("$name")
    fi
done < "$list"

echo "$done converted into $results"
[ ${#failed[@]} = 0 ] || { printf 'failed: %s\n' "${failed[@]}" >&2; exit 1; }
