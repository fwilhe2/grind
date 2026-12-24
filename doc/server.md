<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A server behind the browser shell

**Status: the store, its history and the deployment are built (§11); live editing and the rest
are a plan (§7).** §10's questions are answered there.
`doc/web-shell.md` stays normative for `ui_web/`. `doc/plan.md`'s R1–R7 and the architecture
rules in `CLAUDE.md` outrank every word here.

## 1. The one rule: the server is found, never required

`ui_web/dist` is a static page today and it stays one. Served from GitHub Pages, from
the `grind-web-static` image or from `python -m http.server`, it must do exactly what it does
now — open bytes, edit, download — with no request to anything it did not fetch already.

`ui_web/smoke-static.js` holds this: it drives the shipped bundle over plain HTTP, in
`ui_web/smoke.sh` and in CI against the `grind-web-static` image, and fails on any request but the
probe and the page's own files.

So the page **probes** and never assumes:

- On start it asks `GET api/v1/hello` **relative to its own address**. A 404, a network error or
  a body it does not understand means *no server*, and the page is the page it is today. Nothing
  is shown about a server that is not there.
- A server answers with its protocol version, its `grind_core::build_info` and what it offers
  (`store`, `live`, …). The page turns on exactly those features.
- **Same origin only, at first.** A server is the thing that serves the page, so there is no CORS,
  no mixed content, no configuration and no second URL anybody types. A Pages-hosted page talking
  to somebody's home server (`?server=https://…`) is a later, separate decision — it needs CORS,
  credentials in the browser and an answer to version skew (§5.4) — and is listed in §10.

Inside `ui_web`, everything a server changes goes through one seam — a `Backend` with two
implementations, `Local` (today's file picker and download, unchanged) and `Remote`. A command in
`command.rs` that needs a server is simply absent from the palette when there is none, by the same
omission rule that already hides the sheet's verbs over a text document.

## 2. What it is, physically

**`grind serve DIR`** — a suite-level verb of the `grind` binary, as `grind lsp` is. The code is its
own crate, **`grind-server`** (`server/`), and `grind-cli` is a thin arm over it. One binary, no
second thing to package.

- **Stack**: `tiny_http`, synchronous, a thread per request. Plumbing, so it can be lazy
  (`CLAUDE.md`). Chosen over the `axum`/`tokio` this section first named once the server became
  loopback-only (§5): a person's own documents need no async runtime, and `hyper` and `h2` are
  on R12's list of client crates. Measured, stripped release `grind`: 41,185,880 bytes with the
  feature, 40,680,264 without — 1.2 %, so it is on by default. SV5's WebSocket is a decision
  of its own: `tungstenite` is on the same list.
- **It serves the page.** `grind serve` serves a `dist/` (`--dist`, defaulting to one embedded in
  or installed beside the binary) as well as `/api/v1/`. That is what makes same-origin free, and
  it means **the page and the server are always the same build** (§5.4).
- **R11 holds**: `grind-server` opens documents, so it does not depend on `grind-build`. A
  generator stays something a person runs.
- **AGPL §13**: a server is exactly where it applies. The About dialog already carries the build
  stamp; the server adds a source link to `hello` and the page shows it.
- **Deployment**: `deploy/` has two images, `grind-web-static` (the page) and `grind-web-server`
  (the page, `grind serve --history`, git); `doc/web-shell.md` § Deployment describes both.
  Loopback-only means a proxy beside grind in every sample of the second, and that proxy asks
  for a login.

## 3. What it can do

In the order it should be built, each tier useful without the next.

### Tier 1 — a place documents live (the store)

- **A directory of flat ODF files** is the store — `DIR`, nothing else. Not a database and not the
  model: the store keeps ODF bytes, as `doc/flat-first.md` says, and that buys the thing no
  database would: **every other client opens the same files**. `grind sheet set DIR/budget.fods
  A1 1`, the GNOME window, `git diff` — they already work on it.
- Stable ids in a sidecar (`DIR/.grind/index.json`: id → path), because a name is not a key.
- **List, open, save, create, rename, delete** over plain HTTP: `GET /api/v1/docs`,
  `GET /api/v1/docs/{id}` (bytes + `ETag`), `PUT` with `If-Match` (412 when somebody else saved
  first — whole-document conflict detection, never a merge, at this tier), `POST`, `DELETE`.
- **Save is the core's save.** The server never writes bytes the page computed blindly: a `PUT`
  is read with `App::open_bytes` and written by the server's own `save_bytes` into the file it
  came from, so R6 splicing and rule 7 (*never worse*, `Error::WouldLose`) hold on the server
  exactly as on a desktop. (The page sends bytes it saved itself; the server checks them by
  reading them, and refuses what does not read.)
- **Other writers.** A file changed on disk while nobody has it open is simply the new document. A
  file changed on disk while a session has it open is a conflict notice (`notify` crate for
  inotify/FSEvents, or a cheap mtime check on every request at first).
- In the page: a **library** pane on the welcome screen (Open from server / New on server), Save
  writing back instead of downloading, Download still there. A second device sees the
  documents.

### Tier 2 — history

- **Versions are git commits** when `DIR` is a git repository: each server save is a commit with
  the editor's name, so *history*, *diff* and *restore* are `git log`, R6's one-line diffs and a
  checkout — the property the flat form and splicing were built for. Run the `git` executable;
  no `gix` dependency for this. Without git, the server keeps nothing but the current file and the
  history verbs are absent (§1's omission rule).
- `GET /api/v1/docs/{id}/history`, `…/at/{rev}` (bytes, opened read-only in the page),
  `POST …/restore`.
- Optionally the projection beside it (`grind project` is already git's `textconv`), so a diff in
  the history pane reads as cells and blocks rather than XML.

### Tier 3 — things a static page cannot do

Most of what a server usually adds the page already does itself — `.xlsx`/`.docx` import,
spelling, PDF export and preview all run in wasm. What is genuinely new:

- **Search across documents**: every cell and every block of every file. Built, without the index
  a large library would want (§11).
- **Lint the library**: `grind lint` over every file, findings in the library pane. Built (§11).
- **Fetch a URL** for `?doc=` that does not send CORS headers.
- **Sharing a link**: `…/d/{id}` opens that document from the server — read-only or editable, per
  §5.

### Tier 4 — live editing

Several browsers on one document, each seeing the others' edits and carets as they happen. §4 is
how, and it is most of the work.

## 4. Concurrent editing — the design decision

### 4.1 What the core gives us today

Measured in the code, not assumed:

- **The sheet** (`sheet/src/action.rs`): every cell edit is addressed by `(sheet index, Pos)`, and
  **there is no row or column insert or delete at all**. Two people editing different cells
  commute already; the same cell is a last-writer-wins register; the only *structural* actions
  are `InsertSheet`/`RemoveSheet`/`RenameSheet` and charts — and a sheet *index* is unstable
  under insert and remove.
- **The text** (`text/src/action.rs`): three actions, `SetBlock`/`InsertBlock`/`RemoveBlock`,
  addressed by block **index**, and `SetBlock` **replaces the whole block**. Two people typing in
  one paragraph would each overwrite the other's keystrokes. `BlockId`s are stable within an
  `App` but reassigned by a fresh read (`doc/not-doing.md`, *Undo across invocations*).
- **Undo is the inverse of an `Action`** — so rolling local edits back and forth is already a
  core mechanism, not something a collaboration layer has to build.
- **The core is deterministic and the same code runs in wasm and natively.** That is the property
  the whole design below rests on.

### 4.2 Two ways to do it

**A — a CRDT library (Yrs, Automerge, Loro) holding the document.** The document is mirrored into
a CRDT; peers exchange CRDT updates; the CRDT merges; the grind `Document` is rebuilt from it.

- For: offline-first and peer-to-peer for free; mature libraries.
- Against, and these decide it:
  1. **A second model of every field of `Document`** — cells, formats, styles, merges, filters,
     rules, names, charts, checkboxes, blocks, runs, tables — kept in step in both directions
     forever. `doc/projection-sheet.md` exists because one extra spelling of the model already
     needed a mechanical guard; this would be a fourth, and the one with the most complicated
     semantics.
  2. **A CRDT merges syntax, and ODF semantics are the product.** Renaming a sheet rewrites every
     formula that names it (`formula::rename`, an AST substitution). A CRDT that merges a
     concurrent formula edit with that rename produces a formula naming a sheet that no longer
     exists. Only the core can merge it correctly, because only the core knows what a reference
     is — the same argument `CLAUDE.md` makes against an Excel library with a translator.
  3. **It contradicts *store ODF bytes, never the model*.** CRDT history is the model, serialised,
     and stranded by the next change to it.
  4. Its main strength — no authority — is exactly what having a server makes unnecessary.

**B — the server sequences, every client rebases by replay** (ProseMirror's collab model, Figma's
in spirit). **Recommended.**

- The server holds **one `App` per live document**, in one task (an actor: no locks across
  documents, one order per document). Clients send **operations**; the server applies them in the
  order they arrive, numbers each one, and broadcasts it.
- A client applies its own operations at once (optimistically) and keeps them as *pending*. When
  the server's next operation arrives it **undoes its pending operations** (the core's inverses),
  applies the server's, **maps** its pending operations through it, and re-applies them. When its
  own operation comes back numbered, it is no longer pending.
- Because both sides run the same core, *replaying the same operations in the same order gives the
  same document* — on the server, on every client, and in a test. Convergence is a property of
  determinism, not of a merge algorithm.
- A same-cell conflict is resolved by order and **shown**: the loser's cell changes under them, and
  a notice says who changed it — rather than a CRDT's silent interleaving.
- Offline works for as long as the server keeps the operations since the client's last version
  (the op log, §4.4): reconnecting is one long rebase. A document diverged further than that is a
  whole-document conflict, Tier 1's 412.

### 4.3 What B needs from the core

The work is not the server; it is making operations **addressed by identity and mappable**. A new
layer above `Action`, in each app crate (R8: the *mechanism* — version numbers, pending queue,
rebase loop — is generic and lives in `grind_core::collab`; the operations are the apps'):

| Operation | Addressed by | Mapped through a concurrent… |
|---|---|---|
| sheet: enter / clear / format / style a cell or range | `SheetId` + `Pos` | nothing (cells commute; same cell = order wins) |
| sheet: insert / remove / rename sheet | `SheetId` | a rename re-runs `formula::rename` over the other side's formulas — **intent, not text** |
| sheet: tracks, merges, filters, rules, names, charts | `SheetId` + their own key | mostly nothing; merge-over-merge is refused like it is today |
| text: insert text, erase | `BlockId` + offset | an insert or erase earlier in the same block shifts the offset |
| text: split, join | `BlockId` + offset | the offset moves to the block it now lives in |
| text: set kind, character style over a span | `BlockId` + span | the span shifts like an offset pair |
| text: insert / remove / move block | `BlockId` | a removed target makes the op a no-op, reported |

Three changes follow, each worth having anyway:

1. **`SheetId`** — a stable id for a sheet, the way `BlockId` is for a block.
2. **Text operations finer than `SetBlock`.** `App::insert_text`, `erase`, `split_block`,
   `join_block` already exist as *calls*; they become *operations* that can be sent, mapped and
   replayed. `SetBlock` stays the undo entry underneath.
3. **Ids that survive the wire.** The server's `App` is the one place ids are assigned; a joining
   client receives them with the snapshot (§4.4) instead of re-reading the bytes and inventing its
   own.

The position mapping is the one genuinely subtle piece, and it is small: an offset in one block
through an insert or erase in the same block. That is the case a sequence CRDT exists for, and
with a sequencer it is a dozen lines and a property test.

### 4.4 State on the server

- **While a document is live, the server's `App` is the truth**; the file is not rewritten per
  keystroke. It is **flushed** with `save_bytes` — R6, rule 7, a git commit if Tier 2 is on — on
  idle, on an interval, and when the last client leaves.
- Between flushes an **append-only op log** per document survives a crash. It is model-shaped, so
  it is ephemeral by rule: replayed on start by the same build, flushed and deleted; a server
  started by a different build than the log's refuses to replay it and keeps it beside the file.
- **A flush the core refuses** (`Error::WouldLose`) leaves the file alone, keeps the session and
  the log, and tells every client — the same sentence the desktop shells show.
- **A joining client** gets the flushed bytes plus the operations since, or — simpler and the
  first version — the server's current `save_bytes` plus the ids (§4.3, item 3) and the version number.

### 4.5 What else live editing needs

- **Recalculation.** Values are derived; operations carry inputs. Each side recalculates. Risk:
  wasm and native may disagree in the last bit of a transcendental function (`libm` vs. the
  platform's), which could show as a different 15th digit. Test it with
  `sheet/tests/data/functions/` evaluated both ways before trusting it; the fallback is the
  server broadcasting cached values for formula cells.
- **Presence**: every client's caret and selection, as the suite's own addresses (`B7`,
  `C2:D9`, `#intro+5`) — ephemeral, never stored, drawn by the page as a coloured caret or cell
  outline with a name.
- **Undo means *my* edits.** Ctrl+Z inverts the user's own last operation, mapped through
  everything since; if it no longer applies (the cell was changed since by someone else, the
  block was deleted) it is reported, never forced. `App`'s history is per process and stays the
  answer for one person; this is a separate stack in `grind_core::collab`.
- **Version skew** is impossible by construction while the server serves the page (§2); the
  handshake still compares `build_info` and makes the page read-only, with a reload offered, when
  they differ.

## 5. Who may do what

A home server first. In order:

1. **No authentication**, bound to `127.0.0.1` and nothing else — no option names another address
   (R12, `doc/local-only.md`). Another computer is a reverse proxy the person runs, named with
   `--host`. A name for presence is asked once and kept in `localStorage`.
2. **A trusted header** from a reverse proxy, built as `--user-header NAME` (§11): the proxy asks
   for the login and says who it was, and that user is the author of what they write. grind stores
   no passwords, builds no login page and keeps no list of users. Off unless named, since a header
   is worth only what the proxy in front makes it worth: it must replace what the browser sent
   under that name. `doc/hosting.md` has which proxy sets which.
3. Per-document read-only links (a random token in `…/d/{id}?k=…`) if sharing outside the
   household is wanted.

Accounts, roles and permissions per document are a product of their own and stay out (§9).

## 6. CLI parity (rule 4)

The server is a capability, so `grind` reaches it: `grind serve` is the server, and every store
verb is plain HTTP that `curl` reaches. Two more are cheap and worth it:

- `grind remote ls|get|put|history URL` — the store from a terminal. `grind search DIR TEXT` is built
  and needs no server.
- **A CLI edit to a live document** must go through the server, or the next flush overwrites it.
  Either the server takes a lock file in `DIR/.grind/` that every `grind` writer honours (refuse,
  name the server), or — later — `grind sheet set http://host/d/{id} A1 1` sends an operation.
  The lock is the first answer, and it is built (§11).

`doc/feature-matrix.md` gains a *server* column; the desktop shells could join a live session later
(they are Rust and link the same core), but nothing here promises it.

## 7. Not built: the plan

| | What | Exit criterion |
|---|---|---|
| **SV4** | Core prep: `SheetId`; text operations finer than `SetBlock`; `grind_core::collab` (versions, pending, rebase); position mapping | **Convergence test**: N simulated clients, random operations, random delivery delays, all end with byte-identical `save_bytes` — a loop-F-shaped property over the vendored documents |
| **SV5** | Live sessions over WebSocket: the actor, broadcast, rebase in the page, op log, flush | Two pages typing in one paragraph lose no keystroke; killing the server mid-session loses nothing after restart |
| **SV6** | Presence and per-user undo | Carets of others drawn in both panes; Ctrl+Z never undoes someone else's edit |
| **SV7** | Tier 3: `?doc=` proxy | — |
| **SV8** | Read-only links | — |

SV4 is the real decision: it is where the core gains a layer, and it should not start until the
store has been lived with.

## 8. Testing

- The server in-process with `tower`'s test client — no port, no browser, `cargo test -p
  grind-server`.
- The page against a real `grind serve` in `ui_web/smoke.sh` (jsdom has `fetch` and a WebSocket
  polyfill); the no-server half of the smoke test stays exactly as it is, and is the check §1's
  rule is kept.
- SV4's convergence property is the important one and is pure Rust: no network, operations
  delivered by a seeded scheduler, the same seed reproducing the same interleaving.
- Recalculation parity wasm/native (§4.5) over the function samples, in CI's wasm job.

## 9. What this will not do

- **Be required.** Every feature of the page without a server stays.
- **Store the model as the document.** The file on disk is ODF; the op log is ephemeral.
- **A CRDT library as the document**, for §4.2's reasons. If peer-to-peer or long offline
  divergence ever becomes a requirement, a sequence CRDT *inside a text block* is the place it
  would go, and nowhere else.
- **Accounts, a user database, per-document permissions.** A reverse proxy's identity is enough.
- **Comments, suggestions, tracked changes.** The model carries none of them (`doc/not-doing.md`);
  live editing does not change that.
- **Scale.** One process, one machine, documents in memory while open — a household or a team,
  not a SaaS.

## 10. Open questions — answered 2026-11-08

1. **The store first**: it is built; live editing waits until the store has been lived
   with.
2. **Same origin only.** A page hosted elsewhere talking to a home server is not planned.
3. **`server` is on by default** in `grind` — §2's measurement.
4. **Git as the history**, run as the `git` executable; without a work tree there is none.
5. **Still open**, and only a question once a document can be live (SV5).
6. **The person's own computer.** The server is loopback-only by R12; anything wider is their
   reverse proxy.

## 11. As built

`server/` (`grind-server`), reached as `grind serve DIR [--port N] [--page DIST] [--host NAME] [--history]
[--user-header NAME]`.
`Server::handle` is a function from a request value to a response value, so `server/tests/api.rs`
runs the whole API with no socket; `listen.rs` adds one real request over loopback.

| Request | Answer |
|---|---|
| `GET api/v1/hello` | `protocol`, `commit`, `build`, `offers` (`store`, and `history` in a work tree), `source`, and with `--user-header` `user`: the name, or `null` when the request brought none |
| `GET api/v1/docs` | `{"docs": [{id, name, kind, size, modified, etag}]}`, every `.ods`/`.fods`/`.odt`/`.fodt` below `DIR` |
| `GET api/v1/docs/{id}` | the bytes, with `ETag` |
| `PUT api/v1/docs/{id}` | `If-Match` required (428 without; `*` is "replace theirs"); 412 with the current `ETag` when stale |
| `POST api/v1/docs?name=N` | a new document at `N`, a path below `DIR` whose folders are made; 409 when it exists, 400 for another extension, a part that is empty or starts with a dot, or a folder that is a link |
| `PATCH api/v1/docs/{id}` `{"name"}` | rename or move, `name` being the whole path as the list has it; the extension may not change, since the form is in the bytes |
| `DELETE api/v1/docs/{id}` | moves the file into `.grind/trash/`, which keeps it when there is no history to |
| `GET api/v1/lint` | `grind lint` over every document: `{"checked": N, "docs": [{id, name, diagnostics, truncated, error?}]}`, with only the documents something was found in and those that do not read |
| `GET api/v1/search?q=TEXT` | `{"hits": [{id, name, at, text}], "truncated", "unread": [{name, error}]}`, at most 500 hits, `at` an address as `sheet find` and `text find` print it; 400 without a text |
| `PUT`, `DELETE api/v1/docs/{id}/open?page=NAME` | the page `NAME`, letters and digits it chose, has the document open, or closed it; 204 |
| `GET /d/{id}` | 302 to the page with that document open |
| `GET …/{id}/history`, `GET …/{id}/at/{rev}`, `POST …/{id}/restore` `{"rev"}` | `git log --follow`, `git show`, and a save of the old bytes; 404 without a work tree |

- **A version is a hash of the bytes** (FNV-1a), not an mtime, so another program writing the
  file is a new version and the next stale save is a 412 — the "other writers" case needs no
  watcher.
- **A write is checked, then written as sent.** The bytes must be the kind and form the name says
  and must read; then they are written atomically. The page's bytes already are the core's
  `save_bytes` against the bytes the server served, so R6 and rule 7 are held where the document
  was edited; re-saving them on the server would be the identity. `a_save_from_the_page_is_the_file_the_cli_would_write`
  compares the file with the same edit made through the core.
- **Every save is a commit** of that path only (`git commit -- path`), under the repository's
  identity or `grind serve`'s when it has none; `.grind/` ignores itself from inside. Twenty
  one-cell saves are twenty one-line commits (`in_a_git_work_tree_every_save_is_a_commit`).
- **With `--user-header`, the user is the author** of the commit of each write; the committer stays
  the server's identity. The header's value is the name, and the email is `<value>@grind-serve.invalid`
  unless the value is an address itself. A write with no such header, with two of them (one may be
  the browser's own), or with a value git would change or misread (control characters, `<`, `>`,
  nothing but punctuation, more than 200 characters) is a 403 and changes nothing; reading needs no
  name. A document committed "as it was found" has the server as its author, since nobody here wrote
  it. `Authorization` and `Cookie` are refused as the header, because they carry secrets.
- **A header is ASCII**: `tiny_http` drops a request with anything else in one, so the header to
  name is the one with the login, not the one with the person's display name.
- **`--history` makes the repository** when `DIR` is in none, and is an error without git: a
  server asked to keep versions does not start without them. A document another program wrote and
  nobody committed is committed as it was found before a save, a rename or a deletion touches it,
  so the first save over it loses nothing.
- **Loopback is not a wall.** Every page the person's browser opens can reach `127.0.0.1`, so the
  server answers only requests addressed to `localhost`, `127.0.0.1` or a `--host` name (DNS
  rebinding is a 421), and a write needs the page's `X-Grind-Request` header and, when the
  browser sends an `Origin`, one of those names (a forged form is a 403).
- **The page** probes on start (`ui_web/src/server.rs`). A different `commit` is a different
  build: the page says so and talks to nothing. With a server it lists the library on the welcome
  pane and is where Save puts a document (`doc/web-shell.md`, "Saving"), and says there who saves:
  `hello`'s user, or, from a server that names none, the page's own `identity.name`, which the server
  never hears of. The palette adds *Delete
  from the server…* and *Earlier versions…* — a version opens as a document of the tab and
  *Restore:* puts it back. A server's document is not copied into the browser's recent list.
- **Open… and close.** With a server, Open… asks whether the document is on this computer or the
  server and lists the latter's; × closes the open document and goes back to the library.
- **Deployment**: `deploy/Dockerfile`'s `server` target is the page, `grind` and git from one tree
  on distroless, with the page where `grind serve` looks without `--page`
  (`/usr/share/grind/web`). `deploy/server/smoke.sh` starts its Compose file and holds the login,
  the document in the host's directory, and it and its versions after a restart.

- **A link to a document** is `/d/{id}`: a redirect to the page with `?open={id}`, relative so that
  it holds behind a proxy that serves the page under a path, and only for what is written as an id.
  The page opens it from the library, editable, or says it is gone; *Copy link* in the palette
  copies it. Who may follow one is whoever the proxy lets in.

- **A folder is part of a name.** There is no verb that makes one: a folder nothing is in would not
  be listed, so saving or moving a document to `trip/packing.fods` makes `trip`, and the id
  survives the move. The welcome pane lists each folder's documents under its name.
- **The `.deb` and `.rpm` of `grind` carry the page** at `/usr/share/grind/web`, from the browser job
  of the same workflow run, so an installed `grind serve DIR` needs no `--page`. The gzip copies
  stay out: they save nothing on the same computer, and made the package 31 MB rather than 20.

- **The library is checked when somebody asks**, never on save: *Check every document* on the welcome
  pane, whose findings are listed by document and open it at the place. The rules, spelling and grammar
  are `grind lint`'s, under the settings of whoever runs the server. The files are read with the store
  let go of, so a save does not wait for it.
- **Search keeps no index**: every search reads every document through the find each application has,
  so it finds what a find bar finds (in a spreadsheet, what was typed rather than what a formula
  comes to), and a file another program wrote a moment ago is found like any other. It is linear in
  the library; an index rebuilt on save is the next step for a library that is slow to search.
  `grind search DIR TEXT` is the same without a server.
- **A command does not write over a document a page has open.** The page says so when it opens one,
  again every minute, and when it closes it or goes away; the server notes it in
  `.grind/open/<id>`, with its address and the time the note ends, three minutes on. Every `grind`
  command that writes a file (`cli/src/write.rs`) looks for the note and refuses, naming the server and
  saying what to do; one that reads, or runs with `--dry-run`, never looks. The server's own writes are
  guarded by `If-Match` as before.
- **A note never outlives its reason.** Every server of the directory holds a system lock on
  `.grind/serving` while its process lives, and the system lets go of it when the process ends, however
  it ends: a note with no such lock beside it holds nothing. That is the check of the process, and
  no process number is trusted for it, since another process may have that number by now. Where locks
  do not reach (a container on a virtual machine's shared folder, some network file systems) the note's
  own end is what is left, or no refusal at all. Then, as when a sleeping tab let its note run out,
  a save is what it was: refused with a 412 when the file changed.
- **The notes cover the `grind` command.** The windows and the terminal do not look for them, nor does any
  other program.
