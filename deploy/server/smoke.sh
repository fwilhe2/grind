#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# compose.yaml as somebody would start it, over a directory made for the purpose: the login is
# asked for, a document saved through it is in that directory and committed under the login's name,
# and it and its versions are still there after a restart.
#
#   deploy/server/smoke.sh IMAGE

set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
export GRIND_IMAGE="${1:?usage: smoke.sh IMAGE}"
export GRIND_PORT="${GRIND_PORT:-8080}"
GRIND_DOCUMENTS="$(mktemp -d)"
GRIND_UID="$(id -u)"
GRIND_GID="$(id -g)"
caddy="$(sed -n 's|^ *image: \(docker.io/library/caddy:.*\)$|\1|p' "$root/deploy/server/compose.yaml")"
GRIND_PASSWORD_HASH="$(docker run --rm "$caddy" caddy hash-password --plaintext smoke)"
export GRIND_DOCUMENTS GRIND_UID GRIND_GID GRIND_PASSWORD_HASH

# A project of its own, so it never takes down one that is running.
compose() { docker compose -p grind-smoke -f "$root/deploy/server/compose.yaml" "$@"; }
trap 'compose down >/dev/null 2>&1; rm -rf "$GRIND_DOCUMENTS"' EXIT

page="http://localhost:$GRIND_PORT"
api="$page/api/v1"
fail() {
    echo "FAIL $1" >&2
    compose logs >&2
    exit 1
}
status() { curl -s -o /dev/null -w '%{http_code}' "$@"; }
login() { curl -sf -u grind:smoke -H 'X-Grind-Request: 1' "$@"; }
await() {
    for _ in $(seq 60); do
        if login "$api/hello" >/dev/null; then return; fi
        sleep 0.5
    done
    fail "it does not answer"
}

compose up -d
await
[ "$(status "$page/")" = 401 ] || fail "the page is served without a login"
[ "$(status "$api/docs")" = 401 ] || fail "the documents are listed without a login"
[ "$(status -u grind:wrong "$api/docs")" = 401 ] || fail "any password will do"
echo "ok   a login is asked for"
# Read to the end: `grep -q` stops at its match, and a curl still writing would fail the check.
login "$page/" | grep grind_web.js >/dev/null || fail "the page is not served"
echo "ok   and the page is behind it"

document="$root/sheet/tests/data/kb/minimal-with-styles.fods"
# The header a proxy must replace: were it passed on, anybody could save as anybody.
login -H 'Remote-User: mallory' -X POST --data-binary "@$document" "$api/docs?name=smoke.fods" >/dev/null
cmp "$document" "$GRIND_DOCUMENTS/smoke.fods" || fail "the document is not in the directory"
echo "ok   a document saved is a file of this directory"
author="$(git -C "$GRIND_DOCUMENTS" log -1 --format='%an <%ae>')"
[ "$author" = "grind <grind@grind-serve.invalid>" ] || fail "the save is committed as $author"
echo "ok   and committed as who logged in, whatever the browser says"

compose restart
await
id="$(login "$api/docs" | jq -r '.docs[] | select(.name == "smoke.fods").id')"
login "$api/docs/$id" | cmp "$document" - || fail "the document did not survive a restart"
[ "$(login "$api/docs/$id/history" | jq -r '.versions[0].subject')" = "Add smoke.fods" ] ||
    fail "its versions are not kept"
echo "ok   it and its versions survive a restart"
