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
#   scripts/mutants.sh main --list     # which changes that would be, one a line
#
# MUTANTS_MINUTES ends the run after that long, and what was tried until then is reported.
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
# A test's directory under TMPDIR is then inside this work tree, and `grind serve` keeps history
# in whatever work tree its directory is in.
export GIT_CEILING_DIRECTORIES="$TMPDIR"

# A crate whose behaviour is tested from the crates built on it: its own tests alone would report
# most of its changes as unnoticed. Each is tried in a pass of its own, with those crates' tests,
# and a timeout of its own: the unmutated run that sets the automatic one tests the crate alone.
declare -A tested_by=([grind-ooxml]="grind-ooxml,grind-xlsx,grind-docx")

passes=()
if [ "${1:-}" = all ]; then
    shift
    chosen=()
    while [[ "${1:-}" == grind-* ]]; do
        chosen+=("$1")
        shift
    done
    if [ ${#chosen[@]} -eq 0 ]; then
        chosen=("${crates[@]/#/grind-}")
    fi
    own=()
    for package in "${chosen[@]}"; do
        if [ -n "${tested_by[$package]:-}" ]; then
            passes+=("--package $package --test-package ${tested_by[$package]} --timeout 300")
        else
            own+=(--package "$package")
        fi
    done
    if [ ${#own[@]} -gt 0 ]; then
        passes=("${own[*]}" "${passes[@]}")
    fi
else
    base="${1:-HEAD}"
    shift || true
    diff=target/mutants.diff
    # `--default-prefix`, since a person's `diff.noprefix` writes paths the tool does not match.
    git diff --default-prefix "$base" -- "${crates[@]/%//src/*.rs}" >"$diff"
    if [ ! -s "$diff" ]; then
        echo "mutants: no change to the library crates since $base" >&2
        exit 0
    fi
    others=()
    for package in "${!tested_by[@]}"; do
        dir="${package#grind-}"
        others+=(--exclude "$dir/**")
        if grep -q "^+++ b/$dir/" "$diff"; then
            passes+=("--in-diff $diff --file $dir/** --test-package ${tested_by[$package]} --timeout 300")
        fi
    done
    passes=("--in-diff $diff ${others[*]}" "${passes[@]}")
fi

# A change can turn a loop into one that allocates without end, faster than the timeout fires:
# one test reached 7 GB of a 16 GB laptop, and the kernel chose what to kill. Where a user
# systemd session can give the run a scope of its own, the run gets 8 GB and no swap, and the
# kernel stops the largest process in it, that test, which counts the change as caught. The
# scope itself goes on: systemd would otherwise stop the whole run after the first such kill.
limit=()
if systemd-run --user --scope --quiet --collect true >/dev/null 2>&1; then
    limit=(systemd-run --user --scope --quiet --collect -p MemoryMax=8G -p MemorySwapMax=0
        -p OOMPolicy=continue)
fi

# Each pass reports into a directory of its own; target/mutants.out is all of them together, also
# of a run that is stopped, and `untried` in it counts the changes that run did not get to.
gather() {
    local pass list planned=0 tried
    rm -rf target/mutants.out
    mkdir -p target/mutants.out
    for pass in target/mutants.pass-*/mutants.out; do
        [ -d "$pass" ] || continue
        for list in missed caught timeout unviable; do
            cat "$pass/$list.txt" >>"target/mutants.out/$list.txt" 2>/dev/null || true
        done
        planned=$((planned + $(python3 -c 'import json, sys; print(len(json.load(open(sys.argv[1]))))' \
            "$pass/mutants.json" 2>/dev/null || echo 0)))
    done
    tried=$(cat target/mutants.out/*.txt 2>/dev/null | wc -l)
    echo $((planned - tried)) >target/mutants.out/untried
}
rm -rf target/mutants.out target/mutants.pass-*
trap gather EXIT

stop_at=()
ends=$((SECONDS + ${MUTANTS_MINUTES:-0} * 60))
for i in "${!passes[@]}"; do
    if [ -n "${MUTANTS_MINUTES:-}" ]; then
        # Interrupted, cargo mutants ends the test it is at and closes its lists.
        stop_at=(timeout --signal=INT --kill-after=60 "$((ends > SECONDS ? ends - SECONDS : 1))")
    fi
    status=0
    # Word splitting on purpose: a pass is its arguments, none with a space, and `**` reaches
    # cargo mutants as a glob of its own.
    set -f
    # shellcheck disable=SC2086
    "${stop_at[@]}" "${limit[@]}" cargo mutants ${passes[$i]} --output "target/mutants.pass-$i" "$@" || status=$?
    set +f
    # 2: some changes were missed; 3: some timed out; 124: out of time. All are the report.
    case "$status" in
        0 | 2 | 3 | 124) ;;
        *) exit "$status" ;;
    esac
done
gather

missed=target/mutants.out/missed.txt
if [ -s "$missed" ]; then
    echo
    echo "Missed — each wants a test, or a line in .cargo/mutants.toml saying why none can see it:"
    cat "$missed"
fi
