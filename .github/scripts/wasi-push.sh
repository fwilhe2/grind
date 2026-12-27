#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later

# wasi-push.sh <grind.wasm> <version> <tag>…: pushes the component to $IMAGE as a Wasm OCI
# artifact under every tag, all of them one digest, pulls it back by that digest and compares the
# bytes. Fetches the `wkg` pinned below when there is none, and wants WKG_OCI_USERNAME and
# WKG_OCI_PASSWORD unless the registry is this machine. Writes `digest=` to $GITHUB_OUTPUT.
set -euo pipefail
WKG_VERSION=0.16.3
WKG_SHA256=6ab856bc447325e3ced12708af76357f31f8d4222208e2ae27371233dcb3a5f1
wasm=$1 version=$2 first=$3
shift 3
here=$(dirname "$0")
registry=${IMAGE%%/*} name=${IMAGE#*/}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

if ! command -v wkg >/dev/null; then
  curl -fsSL --retry 5 --retry-all-errors -o "$tmp/wkg" \
    "https://github.com/bytecodealliance/wasm-pkg-tools/releases/download/v$WKG_VERSION/wkg-x86_64-unknown-linux-gnu"
  echo "$WKG_SHA256  $tmp/wkg" | sha256sum --check
  chmod +x "$tmp/wkg"
  PATH=$tmp:$PATH
fi

"$here/retry.sh" wkg oci push "$IMAGE:$first" "$wasm" \
  --annotation "org.opencontainers.image.source=https://github.com/fwilhe2/grind" \
  --annotation "org.opencontainers.image.version=$version" \
  --annotation "org.opencontainers.image.revision=$(git rev-parse HEAD)" \
  --annotation "org.opencontainers.image.licenses=AGPL-3.0-or-later" \
  --annotation "org.opencontainers.image.description=The grind command as a WebAssembly component"

# wkg stamps the time into what it pushes, so a second push would be a second digest: the other
# tags are given the manifest the first one has. It does not say the digest either.
if [[ $registry == 127.0.0.1:* ]]; then
  api="http://$registry/v2/$name/manifests"
  : >"$tmp/auth"
else
  api="https://$registry/v2/$name/manifests"
  token=$(printf 'user = "%s:%s"\n' "$WKG_OCI_USERNAME" "$WKG_OCI_PASSWORD" |
    curl -fsS --retry 5 --retry-all-errors --config - \
      "https://$registry/token?service=$registry&scope=repository:$name:pull,push" | jq -r .token)
  printf 'header = "Authorization: Bearer %s"\n' "$token" >"$tmp/auth"
fi
type=application/vnd.oci.image.manifest.v1+json
curl -fsS --retry 5 --retry-all-errors --config "$tmp/auth" -H "Accept: $type" \
  -o "$tmp/manifest" "$api/$first"
digest=sha256:$(sha256sum "$tmp/manifest" | cut -d' ' -f1)
for tag; do
  curl -fsS --retry 5 --retry-all-errors --config "$tmp/auth" -H "Content-Type: $type" \
    -X PUT --data-binary "@$tmp/manifest" -o /dev/null "$api/$tag"
done

"$here/retry.sh" wkg oci pull "$IMAGE@$digest" -o "$tmp/back.wasm"
cmp "$tmp/back.wasm" "$wasm"
echo "$IMAGE@$digest: $first $*"
echo "digest=$digest" >>"${GITHUB_OUTPUT:-/dev/null}"
