#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later

# Seed, build once, and run every fuzz target side by side for SECONDS each (default 600).
# A crash lands in fuzz/artifacts/<target>/, each target's output in fuzz/logs/<target>.log;
# the exit status is the number of targets that found something.
#
#   fuzz/run.sh [SECONDS] [TARGET…]
set -uo pipefail

cd "$(dirname "$0")"
seconds="${1:-600}"
shift || true
targets=("$@")
if [ ${#targets[@]} -eq 0 ]; then
    targets=(formula sheet_document sheet_content text_document text_content xlsx docx csv markdown tape
        sheet_projection text_projection evaluate html metafile)
fi

python3 -I seed.py
# Named, because cargo-fuzz otherwise builds for the target it was itself built for, which for a
# prebuilt one is musl, where the sanitizer does not link.
host="$(rustc -vV | sed -n 's/^host: //p')"
rm -rf logs
cargo fuzz build --target "$host" || exit 100
bin="target/$host/release"

mkdir -p logs
for target in "${targets[@]}"; do
    mkdir -p "artifacts/$target" "corpus/$target"
    # A 1 KB file that takes seconds to open is a finding for `grind serve` too.
    "$bin/$target" "corpus/$target" -artifact_prefix="artifacts/$target/" \
        -max_total_time="$seconds" -timeout=10 -rss_limit_mb=2048 \
        >"logs/$target.log" 2>&1 &
done

found=0
for _ in "${targets[@]}"; do
    wait -n || found=$((found + 1))
done
for target in "${targets[@]}"; do
    if ls "artifacts/$target"/* >/dev/null 2>&1; then
        echo "$target: $(ls "artifacts/$target" | wc -l) finding(s)"
    else
        echo "$target: nothing"
    fi
done
exit "$found"
