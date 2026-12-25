<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# One slow save does not stop `grind serve` for everybody

## Problem

`grind serve` answers each request on its own thread, but nearly every answer takes the one lock
around the store (`Server::store`, `server/src/lib.rs:102`) and holds it until it is done. A save
holds it through several runs of `git`, and `Git::run` (`server/src/git.rs:69`) waits for each with no
time limit.

Measured on 2026-12-25, in a store whose repository has a `pre-commit` hook that sleeps for six
seconds: the save took 6.0 s, and a `GET hello` sent meanwhile took 5.3 s instead of 0.4 ms. So:

- a slow hook, a large repository or a slow disk stops the page for everyone using that server;
- a `git` that never returns, such as a hook waiting for something, stops it until it is restarted.

Two more things grow with use, found by reading and not measured:

- `Store::list` reads and hashes every document in the directory each time the page asks for the
  list (`Store::entry`, `server/src/store.rs:344`), and holds the lock while it does.
- There is no ceiling on threads (`server/src/lib.rs:511`): while the lock is held, each request
  that arrives adds a waiting one.

The server listens on this computer only, so this is about waiting, not about an attack. The image in
`deploy/server/` puts a proxy in front of it for several people, which is where it matters.

## Proposal

- **The lock guards the documents, not git.** A save compares versions, writes the file and lets go.
  The commit follows under a lock of its own, in the order the saves were made.
- **Reads do not wait for a commit.** Asking for the list, a document or `hello` needs no git.
- **Git has a time limit.** When it is over, git is stopped, the save stands, and the answer says
  that the history is behind. The next save commits both.

Decision: **what a save answers when its commit has not finished.** Recommended: it still waits for
its own commit, as now, so that *saved* and *in the history* stay one statement. Only the others stop
waiting.

## To do

- [ ] A test with a slow hook that fails today: `hello`, the list and another document's save answer
      while one commit runs.
- [ ] `store.rs`: two locks, and which one each request takes, written beside them.
- [ ] `git.rs`: a time limit and its message; what a later save does with what was left uncommitted.
- [ ] `list` keeps an entry until the file's size or time changes; measure 1,000 documents before and
      after, and leave it out if it does not show.
- [ ] A ceiling on requests being answered at once.
- [ ] `doc/server.md` §2 says how requests share the store; `CHANGELOG.md` under *Fixes*.

## Caveats

- Two saves of one document must still see each other's version: comparing and writing stay under one
  lock.
- History commits only the paths it was given (`Git::commit`). A commit that covers two saves has two
  authors; it needs one commit each, or the order is lost.
