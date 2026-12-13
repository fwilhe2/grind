#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Install the wasm-bindgen that ui_web/build.sh needs: the version Cargo.lock names, as its
# project publishes it, into cargo's bin directory. Does nothing when it is there already.
#
#   scripts/wasm-bindgen.sh

set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
version="$(grep -A1 '^name = "wasm-bindgen"$' "$root/Cargo.lock" \
    | sed -n 's/^version = "\(.*\)"/\1/p' | head -n1)"

if [ "$(wasm-bindgen --version 2>/dev/null)" = "wasm-bindgen $version" ]; then
    exit 0
fi

case "$(uname -sm)" in
    "Linux x86_64") target=x86_64-unknown-linux-musl ;;
    "Linux aarch64") target=aarch64-unknown-linux-gnu ;;
    *) exec cargo install wasm-bindgen-cli --version "$version" --locked ;;
esac

name="wasm-bindgen-$version-$target"
url="https://github.com/wasm-bindgen/wasm-bindgen/releases/download/$version/$name.tar.gz"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
curl -fsSL --retry 3 -o "$work/$name.tar.gz" "$url"
tar -xzf "$work/$name.tar.gz" -C "$work"
bin="${CARGO_HOME:-$HOME/.cargo}/bin"
mkdir -p "$bin"
install -m 755 "$work/$name/wasm-bindgen" "$bin/"
echo "wasm-bindgen $version in $bin"
