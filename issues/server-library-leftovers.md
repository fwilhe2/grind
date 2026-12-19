<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The grind serve library has what a shared folder of documents needs

## Problem

`grind serve` is a working store (`doc/server.md` §11), but a library several people use
day to day misses several small things. §11's "Not done in this pass" and §3's Tier 3 name most
of them:

- **Folders.** The list shows documents in every folder below `DIR`, but a new document can only be
  made in `DIR` itself (`POST api/v1/docs?name=N`, 400 for a name with a slash). Nothing makes a
  folder or moves a document between folders.
- **Search.** Nothing finds a document by what it says. §3 Tier 3 plans an index of every cell and
  block, rebuilt on save.
- **Lint.** `grind lint` exists, but the library pane does not show its findings.
- **Share links.** `…/d/{id}` (§3 Tier 3, §5 item 3) is not built. A link to a document is the
  page's URL plus the person finding it in the list.
- **The `.deb` carries no page.** A packaged `grind serve` without `--page` answers the API only
  (§11). Only the container image is complete.
- **A CLI edit can be overwritten.** `grind sheet set` on a file the page has open is noticed only
  when the page saves next (a 412). §6 plans a lock file in `DIR/.grind/` that every `grind`
  writer honours.

## Proposal

Each item lands on its own, smallest first. Decisions:

- **Folders are folders.** Create and move are a directory and a `rename(2)` within `DIR`. The id
  survives the move (`.grind/index.json`). Nothing outside `DIR` is reachable, as today.
- **Search reads the files.** At this size, search reads every document's text on each query
  through `grind_core` and the apps' viewports, and keeps no index. An index is the upgrade path,
  marked `ponytail:`, once a library is slow to search.
- **Lint on request.** The library pane gets *Check every document*. Its findings are listed per
  document and open the document at the finding. Nothing runs on save.
- **Share links open a document.** `…/d/{id}` opens that document in the page, editable, behind
  whatever login the proxy has. Read-only links with a token (§5 item 3) wait until someone outside
  the proxy's login needs one.
- **The page in the `.deb`** at `/usr/share/grind/web`, where `grind serve` already looks.
- **The lock.** While the page has a document open, the server keeps `DIR/.grind/open/<id>`, and
  every `grind` verb that writes a file refuses one with a lock, naming the server. A stale lock
  (the server is gone) is ignored after its process is checked.

## To do

- [ ] Folders: `POST api/v1/docs?name=dir/N`, `PATCH {"name"}` across folders, a folder create;
      the library pane groups by folder; `server/tests/api.rs`.
- [ ] `.deb`: the page under `/usr/share/grind/web` in `artifacts.yml`; `cli/tests/packaging.rs`
      holds it.
- [ ] Share links: `…/d/{id}` opens the document; *Copy link* in the palette.
- [ ] Search: `GET api/v1/search?q=`, hits as document and address (`B7`, `#intro+5`); the library
      pane's search field; parity in the CLI (`grind remote` or `grep`-like `grind search DIR`).
- [ ] Lint: `GET api/v1/lint`, the pane's *Check every document*.
- [ ] The lock: the server writes and removes it; the CLI's writers refuse; a test that `grind sheet
      set` on an open document refuses.
- [ ] `doc/server.md` §11, `doc/feature-matrix.md`, user guide via `grind text`, `CHANGELOG.md`
      per item.

## Caveats

- **These are independent.** Split off any item that grows; tick each box with its own commit.
- **Search without an index is linear in the library.** That is fine for a household, and it is the
  first thing to change for a team with thousands of documents.
- **The lock covers grind only.** Another program writing the file is still caught by the hash at
  the next save.
- **Out of scope:** merging concurrent saves (`issues/server-merge-on-conflict.md`), who saved
  (`issues/server-who-saved.md`), comparing versions (not filed), live editing (`doc/server.md`
  §4).
