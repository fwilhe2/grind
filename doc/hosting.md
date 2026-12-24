<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Hosting `grind serve` for an experiment

What it costs to have the browser shell with documents behind it somewhere other than your own
desk, cheapest first. **Researched 2026-12-13**: prices move, and several moved this year, so look
at the linked page before paying. Nothing here was deployed. What was measured is marked so.

## In short

| You want | Use | Costs |
|---|---|---|
| To show the page, no documents kept | `grind-web-static` files on any static host | nothing |
| Your own devices to reach your documents | `grind serve` at home, Tailscale in front | nothing; your computer has to be on |
| A server for an afternoon | GitHub Codespaces | nothing, up to 60 hours a month |
| A server that stays | a small VPS with `deploy/server/compose.https.yaml` | about €6 a month plus VAT |

**Start with Tailscale.** It needs no public address, no login of ours, no new machine and no
container, and the documents stay where they are. Take the VPS when something has to answer while
your computer is off: the Compose file is ready for it.

## What grind needs from a host

- **A disk that stays.** The documents are files in a directory, and `--history` makes it a git
  repository. This rules out most free application platforms, whose disk is emptied at a restart.
- **One copy.** Two servers on one directory is not supported.
- **Something in front of it.** `grind serve` answers on `127.0.0.1` alone, with no option for
  another address (`doc/local-only.md`). A proxy, a tunnel or a port forwarder has to run on the
  same machine, or in the same network namespace as in `deploy/server/compose.yaml`.
- **A login, unless the way in already has one.** Whoever reaches the server can read, overwrite
  and delete every document.
- **The name, in advance.** A request for a host grind was not given is refused, and so is a save
  from a page under another name. Measured: 421 and 403. Start it with
  `--host the.name.people.type`; without the port.
- **Little else.** Measured on x86-64 with a debug build: 23 MB of memory idle, and 135 MB at the
  most while taking in a spreadsheet of 22 MB. A machine with 512 MB is enough, and 1 GB is
  comfortable with Caddy beside it. The images are built for amd64 and arm64, so ARM machines do.

## Free, on a computer you have

### Tailscale

A private network between your own devices. `tailscale serve` puts a local port on it under a
name ending in `.ts.net`, with a certificate. Only devices signed in to your network reach it,
which is the login.

```sh
grind serve ~/Documents --history --port 8080 --host my-computer.my-net.ts.net
tailscale serve 8080
```

The Personal plan is free for up to six people ([pricing](https://tailscale.com/pricing)), for
non-commercial use. [Serve](https://tailscale.com/kb/1312/serve) listens where grind does, on
`127.0.0.1`.

`tailscale funnel` is the same for the whole internet, on
[every plan](https://tailscale.com/kb/1223/funnel), with bandwidth limits. It has **no login**, so
put it in front of the Caddy of `deploy/server/compose.yaml` and not of grind itself.

### Cloudflare Tunnel

`cloudflared` on your computer connects out to Cloudflare, which answers under a name in a domain
you own. No port is opened at home. Cloudflare Access in front of it asks for a login; it is
reported free for up to 50 people. Cloudflare sees the traffic in the clear.

The kind without an account, [Quick Tunnels](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/do-more-with-tunnels/trycloudflare/),
fits badly: the name is random and new each time, so grind has to be started after the tunnel with
`--host` set to it, and anyone with the address is in.

## Free, on somebody else's computer

### GitHub Codespaces: a throwaway

A Linux machine with your repository on it, in the browser. A forwarded port is
[visible only to you](https://docs.github.com/en/codespaces/developing-in-a-codespace/forwarding-ports-in-your-codespace)
unless you say otherwise, so GitHub's login is the login.

There are two, and **Code ▸ Codespaces ▸ … ▸ New with options** on the repository's page asks which,
under *Dev container configuration*.

**Try grind** takes the server and the page out of the published image and compiles nothing. The
server starts in the terminal by itself. It is the newest build of `main`, whatever branch is
checked out, and runs some ten minutes behind a push; a new codespace gets the newest one.
After it was stopped, `scripts/run.sh serve` starts it again.

**Develop grind**, which is also what **Create codespace on main** gives, runs the commit that is
checked out. The machine comes with Rust and what the page is built with. In its terminal:

```sh
scripts/run.sh serve
```

That builds the commit that is checked out, page and server, and opens the page when it answers;
the address is printed too. The first build takes about ten minutes on two cores, a start without
changes some seconds.

In both, a library of demonstration documents is made the first time, in
`grind-documents` beside the checkout, and kept from then on with a version for every save.
`scripts/run.sh serve DIRECTORY` takes documents of your own. A codespace from before
`.devcontainer/` existed needs **Codespaces: Rebuild Container** from its command palette.

Leave the port private: there is no other login.

The [free quota](https://docs.github.com/en/billing/concepts/product-billing/github-codespaces) is
120 hours and 15 GB a month, and a two-core machine uses it twice as fast: 60 hours. It
[stops](https://docs.github.com/en/codespaces/setting-your-user-preferences/setting-your-timeout-period-for-github-codespaces)
after 30 idle minutes by default and after 12 hours always. Keep nothing there that is not pushed.

### Google Cloud's free machine: not quite free

One `e2-micro` in three US regions with 30 GB of disk and 1 GB of outgoing traffic a month is
[free](https://docs.cloud.google.com/free/docs/free-cloud-features). Its public IPv4 address is
reported to cost about $3.65 a month, and the disk the console offers by default is not the free
kind. For that money a VPS in Europe is the simpler machine.

### What does not work

- **Render's free services** have [no disk that stays](https://render.com/docs/free): the
  documents are gone after 15 idle minutes.
- **Cloud Run** and other function hosts: the same, and more than one copy may run.
- **GitHub Pages, Cloudflare Pages, Netlify** run no server. They are right for the static page,
  which keeps documents on the visitor's device.

## A few euros a month

| | Machine | A month | Note |
|---|---|---|---|
| [Hetzner](https://www.hetzner.com/cloud/) CX23 | 2 cores, 4 GB, 40 GB | €5.49, plus €0.50 for IPv4, plus VAT | billed by the hour; sometimes sold out |
| Hetzner CAX11 | the same on ARM | €5.99, the same on top | |
| [IONOS](https://www.ionos.de/server/vps) VPS S+ | 1 core, 2 GB, 60 GB | €5 | €10 once to set up; monthly notice |
| [Fly.io](https://docs.fly.io/about/pricing) | 1 shared core, 512 MB | from $3.69, plus $0.15 per GB of disk | US price, Europe is dearer; $5 of use a month is free with a card |

Hetzner's price is from its own page; the machine's size and the ARM price are from
[comparison sites](https://vpsdex.com/en/activity/hetzner-cloud-pricing-2026/). Billing by the hour
is what makes it good for an experiment: an afternoon costs cents, and deleting the machine ends
it.

On any of the first three, with a domain whose DNS points at the machine:

```sh
git clone https://github.com/fwilhe2/grind && cd grind
mkdir -p deploy/server/documents
hash="$(docker run --rm caddy:2 caddy hash-password --plaintext 'the password')"
printf "GRIND_PASSWORD_HASH='%s'\nGRIND_HOST=grind.example.com\n" "$hash" > deploy/server/.env
docker compose -f deploy/server/compose.yaml -f deploy/server/compose.https.yaml up -d
```

Fly.io could come out at nothing for a small server, but it runs one image per machine and ours
has no proxy in it. It would take an image of its own with Caddy and grind together.

## Who saved what

With `--history` every save is a version, and with `--user-header NAME` it has the user the proxy
named as its author, whom *Earlier versions…* and `git log` then show:

```sh
grind serve ~/Documents --history --user-header Tailscale-User-Login --host my-computer.my-net.ts.net
```

| In front | The header | |
|---|---|---|
| the Caddy of `deploy/server/` | `Remote-User` | set up already |
| [Tailscale Serve](https://tailscale.com/kb/1312/serve) | `Tailscale-User-Login` | removes the browser's own. Not set for tagged devices, nor by Funnel |
| [Authelia](https://www.authelia.com/integration/trusted-header-sso/introduction/) | `Remote-User` | the proxy that asks Authelia has to copy it from the answer |
| [oauth2-proxy](https://oauth2-proxy.github.io/oauth2-proxy/configuration/overview) | `X-Forwarded-User` or `X-Forwarded-Email` | as the proxy itself; for nginx's `auth_request` it answers with `X-Auth-Request-User` |

**The proxy must take the header off what comes in.** grind believes it, so a proxy that passes on
what the browser sent lets anybody save as anybody. Setting it replaces it: `header_up Remote-User …`
in Caddy, `proxy_set_header Remote-User …` in nginx. With Caddy's `forward_auth`, remove it first,
in a `route` so that the order holds:

```
route {
	request_header -Remote-User
	forward_auth authelia:9091 {
		uri /api/authz/forward-auth
		copy_headers Remote-User
	}
	reverse_proxy 127.0.0.1:8080
}
```

To try it, send one yourself, logged in, and look at who `git log` says it was; `deploy/server/smoke.sh`
does that:

```sh
curl -u grind:password -H 'X-Grind-Request: 1' -H 'Remote-User: mallory' -X POST \
  --data-binary @some.fods 'https://grind.example.com/api/v1/docs?name=test.fods'
```

A save without the header is refused, since it went around the proxy. So is one with the header
twice. Without a proxy leave the option out: nobody is there to vouch for a name.

## Before putting documents on it

- **Keep a copy.** The directory is a git repository, so `git clone` over SSH is the backup.
- **Use a long password.** There is no limit on guesses.
- **Not for strangers.** There are no accounts, and everybody who gets in can delete everything.
  For a public demonstration, use the static page.

## Not checked

- Tailscale, Authelia and oauth2-proxy with `--user-header`: the headers are from their documentation.
  Only Caddy was run.
- That Tailscale, Codespaces and Cloudflare hand grind a host name it accepts. With `--host` set
  it accepts both that name and `localhost`, which covers what a proxy usually sends.
- Cloudflare's limit of 50 people and Google's price for an address: from third parties, not from
  their own pages.
