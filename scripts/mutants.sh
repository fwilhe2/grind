#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later

# Try cargo-mutants on the lines changed since BASE, and list the changes no test noticed.
# A report to read, not a gate: missed changes do not fail it. `.cargo/mutants.toml` says which
# crates and tests.
#
#   scripts/mutants.sh                 # what is not committed yet
#   scripts/mutants.sh HEAD~1          # the last commit
#   scripts/mutants.sh main -j 4       # since main, four at a time; the rest goes to cargo mutants
#
# The diff's new side is the tree checked out, so an older commit wants a worktree of its own.
# Each job copies the tree and builds in it, about 2 GB: TMPDIR, if unset, is target/mutants.tmp,
# not a /tmp that may live in memory. The results are in target/mutants.out. A commit of 37
# changes (68a3957f) took 7 minutes at `-j 3` on eight cores.
set -euo pipefail
cd "$(dirname "$0")/.."

base="${1:-HEAD}"
shift || true

mkdir -p target
diff=target/mutants.diff
# Core, sheet and text: the semantics live there, and a shell's tests do not catch a drawing bug.
# `--default-prefix`, since a person's `diff.noprefix` writes paths the tool does not match.
git diff --default-prefix "$base" -- 'core/src/*.rs' 'sheet/src/*.rs' 'text/src/*.rs' >"$diff"
if [ ! -s "$diff" ]; then
    echo "mutants: no change to core, sheet or text since $base"
    exit 0
fi

export TMPDIR="${TMPDIR:-$PWD/target/mutants.tmp}"
mkdir -p "$TMPDIR"

status=0
cargo mutants --in-diff "$diff" --output target "$@" || status=$?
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
