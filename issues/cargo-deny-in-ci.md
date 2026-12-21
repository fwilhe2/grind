<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A known vulnerability in a dependency is caught on the push that brings it in

## Problem

RustSec advisories are checked only when a release is being prepared: the `prepare-release` skill
runs `cargo deny check advisories` by hand. An advisory published between two releases, or a
dependency added with one already open, stays unnoticed until then. Dependabot opens security
pull requests only for advisories that have a fixed version, and only for the dependencies it
watches.

Two more things that are easy to check are not checked at all:

- **Network crates.** R12 (`doc/local-only.md`) forbids any network access.
  `cli/tests/local_only.rs` checks the code, but nothing stops a dependency from bringing in an
  HTTP client or a socket library as a dependency of its own.
- **Duplicate versions.** A crate compiled in two versions costs build time and binary size; the
  usvg pin in `.github/dependabot.yml` exists to prevent exactly that.

## Proposal

[cargo-deny](https://embarkstudios.github.io/cargo-deny/) with a `deny.toml` and one CI job:

- **advisories**: fail on a vulnerability. Report an *unmaintained* notice without failing;
  `prepare-release` already sorts those apart, and rustybuzz and ttf-parser, through krilla and
  usvg, are unmaintained with no advisory.
- **bans**: deny network crates (`reqwest`, `hyper`, `ureq`, `curl`, `isahc`, `surf`, and
  `tokio`'s `net` feature where it can be told apart). Show duplicate versions as warnings.
- **licenses**: off. `core/tests/third_party.rs` already does this, and two lists would drift
  apart.
- **sources**: crates.io only, plus the git dependencies already in the lock file.

The job also runs on a weekly schedule, so a new advisory against an unchanged lock file is caught.

## To do

- [ ] `deny.toml` with advisories, bans and sources as above; `cargo deny check` clean on main,
      with each exception given a reason.
- [ ] A `deny` job in `ci.yml` (`taiki-e/install-action`, version pinned), plus a weekly schedule.
- [ ] Check whether the network bans duplicate what `cli/tests/local_only.rs` already holds; if
      they do, keep one of the two and say why in `doc/local-only.md`.
- [ ] `prepare-release`: its advisories step reads the job's latest result rather than running
      the check itself.
- [ ] `doc/third-party.md`: one line on what the job checks and what it leaves to
      `third_party.rs`.
