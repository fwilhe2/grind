#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later

# proofs.sh [HARNESS…]: proves the harnesses under `#[cfg(kani)]` in grind-sheet, all of them by
# default, one at a time, each within ten minutes and 6 GB of address space
# (`doc/differential-fuzz.md`, part III). Prints a Markdown table, and Kani's counterexample for
# one that fails; its exit status is how many did. Wants Kani, of the version `proofs.yml` pins:
#
#   cargo install --locked kani-verifier && cargo kani setup
set -uo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$PWD/target/kani}
ulimit -v $((6 * 1024 * 1024))
if [ $# = 0 ]; then
  mapfile -t harnesses < <(grep -rhA3 --include='*.rs' '#\[kani::proof\]' sheet/src | sed -n 's/^ *fn \([a-z0-9_]*\)().*/\1/p')
  set -- "${harnesses[@]}"
fi
log=$(mktemp)
trap 'rm -f "$log"' EXIT
failed=0 why=
echo "| Property | Result | Seconds |"
echo "|---|---|---|"
for harness; do
  start=$SECONDS
  if timeout 10m cargo kani -p grind-sheet --lib --harness "$harness" \
    -Z concrete-playback --concrete-playback=print >"$log" 2>&1; then
    result=proved
  else
    failed=$((failed + 1))
    result="**not proved**"
    why+=$'\n'"### \`$harness\`"$'\n\n````\n'"$(grep -E -A12 'Failed Checks|^error|Concrete playback' "$log" | tail -60)"$'\n````\n'
  fi
  echo "| \`$harness\` | $result | $((SECONDS - start)) |"
done
echo "$why"
exit "$failed"
