<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Two people saving one document on grind serve lose nothing

## Problem

Two browsers can open the same document on `grind serve`. Whoever saves second gets a 412, and the
page offers one way forward: replace the other person's version with theirs (`server/src/lib.rs`,
the `If-Match` check; `ui_web/src/save.rs`, "Another program changed … Replace that version").
So one of the two loses their edits, or gives up their own and starts again.

The page also learns about the other save only when its own save is refused. Until then it shows a
version that is no longer the current one.

`doc/server.md` §4 plans live editing (SV4–SV6). That needs a new operations layer in the core,
WebSockets and presence, and §7 holds it back until the store has been lived with. In the
meantime, nothing helps the common case: two people in one document, minutes apart.

§4's facts are also out of date. §4.1 says the sheet has no row or column insert and that edits
to different cells always combine. `sheet/src/action.rs` now has `InsertRows`, `RemoveRows`,
`InsertCols`, `RemoveCols` and `MoveSheet`, so a cell address no longer survives a concurrent
insert, and §4.3's table lacks that case.

## Proposal

A refused save is merged with the version that won, by the core, three ways. The server also tells
an open page when its document changes.

**The merge.** `merge(base, mine, theirs)` in `grind-sheet` and `grind-text`, built on their
semantic diffs (`sheet/src/diff.rs`, `text/src/diff.rs`). `base` is the version the page opened,
`theirs` the one now on the server, `mine` the page's. Decisions:

- **Sheet: cell by cell.** A cell changed on one side takes that side. Changed to the same thing on
  both, it takes that. Changed differently on both, it is a *clash*. Names, styles and charts are
  treated as cells are: one side wins unless both changed the same one.
- **Sheet structure is not merged.** If either side inserted, removed or moved rows, columns or
  sheets, or renamed a sheet, the merge does not combine cells. Addresses would have to be mapped
  through the change, which is SV4's work. Such a merge is reported as one whole-document clash.
- **Text: block by block.** A block added, removed, changed or moved on one side takes that side. A
  block changed on both is a clash. Word-level merging inside one paragraph is SV4's.
- **A clash is asked, never guessed.** The page lists each clash, with both versions side by side,
  and the person picks one side for each. *Save mine as a copy* is always there as well, so a
  person who does not want to decide loses nothing.
- **The result is saved like any save.** The merged document is written by `save_bytes` against
  `theirs`' bytes, so splicing (R6) and rule 7 (never worse, `Error::WouldLose`) hold, and the `PUT`
  goes over `theirs`' ETag.
- **The page has all three.** It keeps the version it opened, has its own edits and fetches
  `theirs`. The merge runs in the page's wasm core and the server is unchanged by it. That also
  works for a server without `--history`.
- **CLI (rule 4):** `grind merge BASE MINE THEIRS -o OUT`. It reports each clash and, by default,
  writes nothing when there is one (exit status 1); `--prefer mine|theirs` settles every clash one
  way. Its argument order lets git use it as a merge driver (`merge.grind.driver`), documented
  beside `grind diff --git`.

**The notice.** `GET api/v1/events` is a stream of server-sent events: one per save, rename or
delete, with the document's id and new ETag. It is plain HTTP over `tiny_http`, with no WebSocket
and no new crate. An open page reacts to an event for its document:

- **No unsaved edits:** it reloads the new version in place and says who saved it (the history's
  author, `issues/server-who-saved.md`).
- **Unsaved edits:** it says the document changed on the server and offers *Merge now*, which is
  the same merge as above, ahead of the 412.

Decision: events come from the server's own writes. A file written on disk by another program is
noticed as it is today, through its hash at the next save. A watcher is added only if that turns
out to matter.

## To do

- [ ] `doc/server.md`: correct §4.1 and §4.3 for row and column insert/remove and `MoveSheet`; add
      merge-on-conflict and the event stream as built tiers before SV4, and renumber §7.
- [x] `grind-sheet`: `merge` over `diff`, cell-level clashes, a whole-document clash on structure;
      tests over the vendored documents (merging a document with itself is the identity; a change
      on one side survives).
- [x] `grind-text`: `merge`, block-level clashes, moves; the same tests.
- [x] Property test: for random non-clashing edits on two sides, `merge` equals applying both,
      and `merge(b, m, t)` and `merge(b, t, m)` give the same document.
- [x] CLI: `grind merge`, `--prefer`, exit statuses, the git merge-driver lines in its help;
      `doc/cli-parity-sheet.md` / `-text.md`; a line in each `examples/sample-*.sh`.
- [ ] Server: `GET api/v1/events` with an event on put, post, rename, delete and restore;
      `server/tests/api.rs`. A long-lived request must not keep the server from shutting down.
- [ ] Page: keep the opened version; on a 412 or an event, merge; the clash list (sheet: cell
      address and both values; text: both versions of the block); *Save mine as a copy*;
      reload in place when nothing is unsaved.
- [ ] `ui_web/smoke-server.js`: two pages edit different cells and paragraphs, both save, and
      nothing is lost; one clash is asked.
- [x] `grind merge` in `doc/feature-matrix.md`, the user guide and `CHANGELOG.md`.
- [ ] The same three for the browser with a server.

## Caveats

- **Not live editing.** Edits meet at save, not as they are typed. SV4–SV6 stay the plan in
  `doc/server.md` §4. This issue does not make them smaller, but it may show they are needed less.
- **A structural change on either side makes the whole document a clash.** That will be common in
  sheets where someone inserts a row. Mapping addresses through it is the first thing to take from
  SV4 if it turns out to be the usual case.
- **Recalculated values are not merged.** The merged document is recalculated, so a formula cell
  shows what its merged inputs give.
- **The events stream holds a thread per open page** (`tiny_http`, a thread per request). That is
  fine for a household or a team (§9, "Scale").
- **Decided against:** a CRDT (§4.2); merging on the server (the page has all three versions); a
  file watcher for now.
