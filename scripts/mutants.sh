#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later

# Try cargo-mutants on the lines changed since BASE, or on every line of the library crates, and
# list the changes no test noticed. A report to read, not a gate: missed changes do not fail it.
# `.cargo/mutants.toml` says which tests.
#
#   scripts/mutants.sh                 # what is not committed yet
#   scripts/mutants.sh HEAD~1          # the last commit
#   scripts/mutants.sh main -j 4       # since main, four at a time; the rest goes to cargo mutants
#   scripts/mutants.sh all             # every library crate whole: about 30,000 changes
#   scripts/mutants.sh all grind-ooxml grind-spell --shard 0/4    # these crates, a quarter of them
#
# The diff's new side is the tree checked out, so an older commit wants a worktree of its own.
# Each job copies the tree and builds in it, about 2 GB: TMPDIR, if unset, is target/mutants.tmp,
# not a /tmp that may live in memory. The results are in target/mutants.out. A commit of 37
# changes (68a3957f) took 7 minutes at `-j 3` on eight cores.
set -euo pipefail
cd "$(dirname "$0")/.."

# The library crates: the semantics live there. A shell's tests do not catch a drawing bug, and
# the CLI's are the slowest and mostly drive the libraries again.
crates=(core sheet text xlsx docx ooxml open print spell grammar build lsp server)

export TMPDIR="${TMPDIR:-$PWD/target/mutants.tmp}"
mkdir -p "$TMPDIR" target

if [ "${1:-}" = all ]; then
    shift
    packages=()
    while [[ "${1:-}" == grind-* ]]; do
        packages+=(--package "$1")
        shift
    done
    if [ ${#packages[@]} -eq 0 ]; then
        for crate in "${crates[@]}"; do
            packages+=(--package "grind-$crate")
        done
    fi
    selection=("${packages[@]}")
else
    base="${1:-HEAD}"
    shift || true
    diff=target/mutants.diff
    # `--default-prefix`, since a person's `diff.noprefix` writes paths the tool does not match.
    git diff --default-prefix "$base" -- "${crates[@]/%//src/*.rs}" >"$diff"
    if [ ! -s "$diff" ]; then
        echo "mutants: no change to the library crates since $base"
        exit 0
    fi
    selection=(--in-diff "$diff")
fi

status=0
cargo mutants "${selection[@]}" --output target "$@" || status=$?
# 2: some changes were missed; 3: some timed out. Both are the report.
case "$status" in
    0 | 2 | 3) ;;
    *) exit "$status" ;;
esac

missed=target/mutants.out/missed.txt
if [ -s "$missed" ]; then
    echo
    echo "Missed — each wants a test, or a line in .cargo/mutants.toml saying why none can see it:"
    cat "$missed"
fi
