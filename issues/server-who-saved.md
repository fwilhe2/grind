<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# grind serve records who saved each version

## Problem

With `--history`, every save on `grind serve` is a git commit. Every commit carries the same name,
though: the repository's identity, or `grind serve`'s own when it has none (`server/src/git.rs`,
`identity`). *Earlier versions…* shows each version's author (`ui_web/src/server.rs`, the history
line), but on a server several people use, that is always the same name. The history cannot say
who changed what.

`doc/server.md` §5 item 2 plans the answer, a trusted header from the reverse proxy, and §11 lists
"an editor's name on a commit" as not done. Every deployment in `deploy/` already puts a proxy
with a login in front of the server, so the proxy already knows who is there.

## Proposal

`grind serve --user-header NAME` takes the user from that request header, which the proxy sets
after its login (Authelia, oauth2-proxy and Caddy's forward auth all can; Tailscale Serve sets
`Tailscale-User-Login`). A save, rename, delete or restore is committed with that user as author.
The committer stays the server's identity, so git records which tool wrote the commit.

Decisions:

- **Off unless named.** Without `--user-header`, every header is ignored and commits are as today.
  A header is trusted only because the person said their proxy sets it.
- **Required when named.** With `--user-header`, a write without the header is refused (403). A
  missing header means a request went around the proxy, and a commit with no name would hide that.
- **The name only.** The header's value is the author's name. The email is
  `<value>@grind-serve.invalid`, unless the value is itself an address. grind keeps no user list
  and no mapping from logins to names.
- **The page sees it.** `hello` reports the user the request came with, so the page can show who
  it is saving as. Without the header it is the name from `identity.name` in the page's settings,
  shown and not trusted.
- **Not presence.** Who has a document open is SV6's (`doc/server.md` §4.5) and stays there.

## To do

- [x] `grind-server`: `--user-header`, author per commit (`git commit --author`), 403 without it,
      `hello` reports the user; `server/tests/api.rs` for each case.
- [x] `deploy/server/`: set the header in the samples' proxy configuration (Compose and
      Kubernetes); run with Caddy 2.11.9 and `grind serve` side by side, without containers.
- [ ] `deploy/server/smoke.sh` checks that a save shows the login's name in `git log`, also when the
      browser sends the header itself. Written, not run yet: it needs Docker, so `container.yml` is
      the first to.
- [x] `doc/server.md` §5 and §11; `doc/hosting.md` (which proxies set which header, and that the
      proxy must strip the header from incoming requests).
- [x] Page: show who it saves as, from `hello`.
- [x] User guide via `grind text`.
- [x] `CHANGELOG.md`.

## Caveats

- **The proxy is the security boundary.** A proxy that passes a client's own `Remote-User` header
  through lets anyone write as anyone. The docs must say to strip it, and the samples must do so.
- **Loopback without a proxy** has no one to vouch for a name. There the flag makes no sense, and
  `grind serve` keeps its single identity.
- **Out of scope:** accounts, roles, per-document permissions (`doc/server.md` §9); presence;
  read-only share links (`issues/server-library-leftovers.md`).
