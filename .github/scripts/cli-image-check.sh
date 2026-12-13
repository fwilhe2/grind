#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later

# cli-image-check.sh small  <image>   # Containerfile.cli
# cli-image-check.sh debian <image>   # Containerfile.cli-debian
#
# Uses an image of the command line the way the user guide says to (9.6), and fails when that
# does not work. The image is one the local Docker daemon has.
set -euo pipefail

kind="${1:?usage: cli-image-check.sh <small|debian> <image>}"
image="${2:?usage: cli-image-check.sh <small|debian> <image>}"

dir="$(mktemp -d)"
trap 'rm -rf "$dir"' EXIT

is_pdf() {
    [ "$(head -c 5 "$1")" = "%PDF-" ] || { echo "::error::$1 is not a PDF"; exit 1; }
}

small() {
    echo "== on a mounted folder"
    grind() { docker run --rm -u "$(id -u):$(id -g)" -v "$dir":/work:z "$image" "$@"; }
    grind text new report.fodt
    grind text insert report.fodt --text 'Written in a container.'
    grind text export-pdf report.fodt report.pdf
    is_pdf "$dir/report.pdf"

    # `--builder default`: the one that sees the daemon's images.
    for base in debian:stable-slim fedora:latest alpine:latest; do
        echo "== copied into $base"
        docker buildx build --builder default --no-cache --output type=cacheonly - <<RECIPE
FROM $base
COPY --from=$image /grind /usr/local/bin/grind
RUN cd /tmp && grind text new a.fodt && grind text export-pdf a.fodt a.pdf && test -s a.pdf
RECIPE
    done
}

debian() {
    # A checkout with two commits, which belongs to this user while the job runs as root.
    git init -q "$dir"
    grind() { docker run --rm -u "$(id -u):$(id -g)" -v "$dir":/job:z -w /job "$image" grind "$@"; }
    commit() { git -C "$dir" -c user.name=ci -c user.email=ci@example.com commit -qam "$1"; }
    grind sheet new book.fods
    grind sheet set book.fods A1 21
    git -C "$dir" add book.fods
    commit one
    grind sheet set book.fods A2 '=[.A1]*2'
    commit two

    cat > "$dir/job.sh" <<'JOB'
set -e
grind --version
test "$(grind --format json info book.fods | jq -r '.sheets[0].name')" = Sheet1
git show HEAD~1:book.fods > /tmp/before.fods
grind diff /tmp/before.fods book.fods > /tmp/changes
grep A2 /tmp/changes
grind text new /tmp/report.fodt
grind text export-pdf /tmp/report.fodt /tmp/report.pdf
test -s /tmp/report.pdf
echo the job ran
JOB

    run() { docker run --rm -i -v "$dir":/job:z -w /job "$image" "$@"; }
    ran() { # ran <how> <what it printed>
        echo "$2"
        grep -qx 'the job ran' <<< "$2" || { echo "::error::$1 did not run the job"; exit 1; }
    }
    for shell in sh bash; do
        echo "== $shell -c"
        ran "$shell -c" "$(run "$shell" -c ". ./job.sh")"
    done
    # GitLab's runner looks for a shell with `sh -c` and writes the job to its standard input.
    echo "== as GitLab starts a job"
    ran "a shell reading its standard input" "$(
        run sh -c 'if [ -x /bin/bash ]; then exec /bin/bash; else exec /bin/sh; fi' < "$dir/job.sh"
    )"
    # GitHub's keeps the container alive with `tail` and runs each step in it.
    echo "== as GitHub starts a job"
    container="$(docker run -d -v "$dir":/job:z -w /job --entrypoint tail "$image" -f /dev/null)"
    said="$(docker exec "$container" sh -e ./job.sh)" || true
    docker rm -f "$container" > /dev/null
    ran "docker exec" "$said"
}

case "$kind" in
    small | debian) "$kind" ;;
    *) echo "$0: unknown image '$kind'" >&2; exit 2 ;;
esac
