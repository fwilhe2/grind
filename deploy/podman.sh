#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# grind for the browser under rootless Podman, on this computer.
#
#   deploy/podman.sh static              # the page alone, at http://127.0.0.1:8080/
#   deploy/podman.sh server [DIR]        # the page with the documents in DIR behind it, same place
#   deploy/podman.sh build               # both images from this checkout, tagged :local
#   deploy/podman.sh kube [DIR]          # server/kubernetes.yaml's pod, proxy and login, at :8081
#   deploy/podman.sh kube-down
#
# Ctrl+C stops `static` and `server`. DIR defaults to ./documents and is made if missing; it
# becomes a git repository unless it is in one, which is where the versions are kept. An image
# built with `build` is used before the published one; GRIND_IMAGE names another, and GRIND_PORT
# another port than 8080. Files the server writes are yours: the container runs as your own uid.

set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
kubernetes="$root/deploy/server/kubernetes.yaml"
caddy="$(sed -n 's|^ *image: \(docker.io/library/caddy:.*\)$|\1|p' "$kubernetes")"
port="${GRIND_PORT:-8080}"

image() {
    if [ -n "${GRIND_IMAGE:-}" ]; then
        echo "$GRIND_IMAGE"
    elif podman image exists "$1:local"; then
        echo "$1:local"
    else
        echo "ghcr.io/fwilhe2/$1:latest"
    fi
}

documents() {
    local dir="${1:-documents}"
    mkdir -p "$dir"
    (cd "$dir" && pwd)
}

case "${1:-}" in
    build)
        for target in static server; do
            podman build -f "$root/deploy/Dockerfile" --target "$target" \
                -t "grind-web-$target:local" "$root"
        done
        ;;
    static)
        echo "grind-web-static: http://127.0.0.1:$port/"
        exec podman run --rm --name grind-web-static -p "127.0.0.1:$port:8080" \
            --read-only --cap-drop ALL --security-opt no-new-privileges \
            "$(image grind-web-static)"
        ;;
    server)
        dir="$(documents "${2:-}")"
        echo "grind-web-server: $dir at http://127.0.0.1:$port/"
        # The host's network, because grind listens on 127.0.0.1 only; keep-id, so the
        # container's user is you and not a subordinate uid that cannot write $dir.
        exec podman run --rm --name grind-web-server --network host \
            --userns=keep-id --user "$(id -u):$(id -g)" \
            --read-only --cap-drop ALL --security-opt no-new-privileges \
            -v "$dir:/documents:z" "$(image grind-web-server)" \
            serve /documents --port "$port" --history
        ;;
    kube)
        dir="$(documents "${2:-}")"
        # What `:z` does for `server`, which kube play does not do for a hostPath.
        if command -v selinuxenabled >/dev/null && selinuxenabled; then
            chcon -R -t container_file_t "$dir"
        fi
        # A password for this run, and the Secret kubernetes.yaml leaves to `kubectl create`.
        password="$(head -c 12 /dev/urandom | base64 | tr -d '/+=')"
        hash="$(podman run --rm "$caddy" caddy hash-password --plaintext "$password")"
        # kubernetes.yaml as it stands, with local changes: the image, your uid for the pod's,
        # and the documents as this directory rather than a claim on a cluster's storage, so
        # the claim's own document goes. The volume keeps the indentation it had.
        {
            printf -- '---\napiVersion: v1\nkind: Secret\nmetadata:\n  name: grind-web-login\n'
            printf '  namespace: grind\nstringData:\n  user: grind\n  password-hash: "%s"\n' "$hash"
            sed -e "s|image: ghcr.io/fwilhe2/grind-web-server:latest|image: $(image grind-web-server)|" \
                -e "s|runAsUser: 65532|runAsUser: $(id -u)|" \
                -e "s|runAsGroup: 65532|runAsGroup: $(id -g)|" \
                -e "s|fsGroup: 65532|fsGroup: $(id -g)|" \
                -e "s|imagePullPolicy: Always|imagePullPolicy: IfNotPresent|" \
                "$kubernetes"
        } | awk -v dir="$dir" '
                function flush() { if (doc !~ /\nkind: PersistentVolumeClaim\n/) printf "%s", doc; doc = "" }
                /^---$/ { flush() }
                /^ *persistentVolumeClaim:$/ {
                    indent = substr($0, 1, index($0, "p") - 1)
                    doc = doc indent "hostPath:\n"; next
                }
                indent != "" && /^ *claimName: grind-documents$/ {
                    doc = doc indent "  path: " dir "\n" indent "  type: Directory\n"; indent = ""; next
                }
                { doc = doc $0 "\n" }
                END { flush() }' \
            | podman kube play --userns=keep-id --publish 8081:8081 -
        echo "grind-web-server: $dir at http://localhost:8081/ (through the pod's proxy)"
        echo "grind-web-server: log in as grind, password $password"
        ;;
    kube-down)
        # The ConfigMap's volume and the login go too, by name, since --force leaves them. The
        # documents are the directory, which stays.
        podman kube down --force "$kubernetes"
        podman volume rm --force grind-web-proxy >/dev/null
        podman secret rm grind-web-login >/dev/null 2>&1 || true
        ;;
    *)
        sed -n '8,12p' "$0" | sed 's/^# \{0,1\}//' >&2
        exit 2
        ;;
esac
