#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later

# Pin fuzz/rust-toolchain.toml to the newest nightly that installs and builds every target,
# looking back up to a week from today. Leaves the pin as it was when none does, and says so on
# standard error; exits 1 then, 0 otherwise.
set -euo pipefail

cd "$(dirname "$0")"
pin=rust-toolchain.toml
old="$(sed -n 's/^channel = "\(.*\)"$/\1/p' "$pin")"

for back in 0 1 2 3 4 5 6 7; do
    candidate="nightly-$(date -u -d "-$back day" +%F)"
    if [ "$candidate" = "$old" ]; then
        echo "$old is the newest nightly; nothing to do" >&2
        exit 0
    fi
    rustup toolchain install "$candidate" --profile minimal >/dev/null 2>&1 || continue
    host="$(rustc "+$candidate" -vV | sed -n 's/^host: //p')"
    if cargo "+$candidate" fuzz build --target "$host" >&2; then
        sed -i "s/^channel = \".*\"$/channel = \"$candidate\"/" "$pin"
        echo "$old → $candidate" >&2
        exit 0
    fi
    echo "$candidate does not build the targets; trying an older one" >&2
done
echo "no nightly of the last week builds the targets; $old stays" >&2
exit 1
