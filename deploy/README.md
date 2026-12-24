<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Running grind for the browser

There are two images. What sets them apart is **where the documents are**.

| | `grind-web-static` | `grind-web-server` |
|---|---|---|
| Documents | stay on the device of whoever opens the page | are kept on the server, in one directory |
| Opening and saving | pick a file; save to it (Chrome, Edge) or download a copy | a list of the documents; Save writes back |
| Earlier versions | none | every save, in a git repository |
| Login | none: there is nothing to protect | required: whoever gets in can read and delete everything |
| To back up | nothing | the directory of documents |
| Copies of it | as many as you like | exactly one |

One login is for everybody: `grind-web-server` is one person's or one household's documents. Every
version carries the name of the login that saved it, so for a name each, give the `basic_auth` block
in `Caddyfile` a line for each person. They all may change everything: there are no accounts, and two people in one document do not see each other type; whoever saves second
is asked before the other's version is replaced.

## `ghcr.io/fwilhe2/grind-web-static`

```sh
docker run --rm -p 8080:8080 ghcr.io/fwilhe2/grind-web-static     # http://localhost:8080/
docker compose -f deploy/static/compose.yaml up -d                # the same, kept running
kubectl apply -f deploy/static/kubernetes.yaml
```

Any web server does as well: the image is the files of `ui_web/dist` and nothing else.

## `ghcr.io/fwilhe2/grind-web-server`

```sh
mkdir -p deploy/server/documents
hash="$(docker run --rm caddy:2 caddy hash-password --plaintext 'the password')"
echo "GRIND_PASSWORD_HASH='$hash'" > deploy/server/.env
docker compose -f deploy/server/compose.yaml up -d                # http://localhost:8080/, user grind
```

Only that computer can open it. `deploy/server/compose.https.yaml` adds a name and HTTPS for other
devices. `deploy/server/kubernetes.yaml` is the same for a cluster, with the documents on a
volume. The top of each file says what it needs.

A plain `docker run -p` does not reach this image: grind answers on `127.0.0.1` only, so every
sample puts a proxy with a login beside it.

On your own computer you need no image at all: `grind serve ~/Documents`. Where else it can run, and
what that costs: `doc/hosting.md`.

## Both

- `deploy/httproute.yaml` or `deploy/ingress.yaml` reaches either one from outside a cluster.
- `deploy/podman.sh static` and `deploy/podman.sh server ~/Documents` run them under rootless Podman.
- `latest` is the newest release, `dev` the newest build of main. To build them yourself:

```sh
docker build -f deploy/Dockerfile --target static -t grind-web-static:local .
docker build -f deploy/Dockerfile --target server -t grind-web-server:local .
GRIND_IMAGE=grind-web-static:local docker compose -f deploy/static/compose.yaml up -d
```

## Coming from `grind-web`

That image is no longer published. It was `grind-web-server` without the versions, so to keep the
documents, take that one: point `GRIND_DOCUMENTS` at the directory you have and set a login. On
Kubernetes the volume claim has kept its name; `kubernetes.yaml` says which Deployment to remove.
