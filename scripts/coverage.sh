#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later

# Which lines of the library crates their own tests run, with cargo-llvm-cov: a table per crate
# and the files with the most lines no test reaches. A report to read beside cargo-mutants'
# (scripts/mutants.sh), never a gate: a miss in a file no test runs wants a test, one in a file
# that is run wants a stronger assertion.
#
#   scripts/coverage.sh          # target/coverage/summary.md
#   scripts/coverage.sh --html   # and target/coverage/html/index.html, line by line
#
# The loops that need soffice or a LibreOffice checkout run when those are there, so a local
# report can reach further than CI's. Needs `rustup component add llvm-tools-preview`.
set -euo pipefail
cd "$(dirname "$0")/.."

# The same crates as scripts/mutants.sh.
crates=(core sheet text xlsx docx ooxml open print spell grammar build lsp server)

out=target/coverage
mkdir -p "$out"

# A failing test still leaves its coverage behind; the report is about what ran.
cargo llvm-cov --no-report --no-fail-fast --locked "${crates[@]/#/--package=grind-}" || true
cargo llvm-cov report --json --summary-only --output-path "$out/coverage.json"
if [ "${1:-}" = --html ]; then
    cargo llvm-cov report --html --output-dir "$out"
fi

python3 - "$out/coverage.json" "$PWD" "${crates[@]}" >"$out/summary.md" <<'EOF'
import json, sys
from collections import defaultdict

data = json.load(open(sys.argv[1]))["data"][0]["files"]
root, crates = sys.argv[2].rstrip("/") + "/", sys.argv[3:]
per_crate = defaultdict(lambda: [0, 0])
files = []
for f in data:
    path = f["filename"].removeprefix(root)
    crate = path.split("/", 1)[0]
    if crate not in crates or not path.startswith(crate + "/src/"):
        continue
    lines = f["summary"]["lines"]
    per_crate[crate][0] += lines["count"]
    per_crate[crate][1] += lines["covered"]
    files.append((lines["count"] - lines["covered"], lines["count"], path))

def pct(covered, count):
    return f"{100 * covered / count:.0f} %" if count else "–"

total = [sum(c[0] for c in per_crate.values()), sum(c[1] for c in per_crate.values())]
print(f"## Coverage: {pct(total[1], total[0])} of {total[0]:,} lines run by a test\n")
print("| Crate | Lines | Run | Not run | |")
print("|---|---:|---:|---:|---:|")
for crate, (count, covered) in sorted(per_crate.items(), key=lambda c: c[1][1] - c[1][0]):
    print(f"| `{crate}` | {count:,} | {covered:,} | {count - covered:,} | {pct(covered, count)} |")
print("\n### The files with the most lines no test runs\n")
print("| File | Lines | Not run | |")
print("|---|---:|---:|---:|")
for missed, count, path in sorted(files, reverse=True)[:30]:
    print(f"| `{path}` | {count:,} | {missed:,} | {pct(count - missed, count)} |")
EOF
cat "$out/summary.md"
