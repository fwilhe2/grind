---
name: audit-pins
description: Audit every pinned or held-back dependency (exact `=` versions in Cargo.toml, Dependabot ignore rules, tool versions in workflows, container images, the LibreOffice oracle image, the fuzz nightly) and the Dependabot configuration itself, so nothing stays on an old version by inertia. Lifts each pin whose reason no longer holds when the gates pass, and reports the rest with what each waits for. Use when the user asks about pinned, outdated, stuck or held-back dependencies, about Dependabot's configuration, or before a release (prepare-release runs it).
---

# Audit the pins

Dependabot moves what it is allowed to move. A pin is outside its reach: an exact `=` version, an
`ignore` rule, a tool version in a workflow, an image tag or digest. Each pin was right when it
was made, for a reason that names a condition ("until krilla-svg moves"). Nobody is told when the
condition clears. This skill finds every pin, checks whether its reason still holds, lifts what
can be lifted, and reports the rest.

Lift what the gates prove safe without asking. Ask the user only when a bump changes something
they would decide: a behaviour change someone using grind would see, a new major version with a
migration, or the oracle image, whose update moves what the loops expect.

## 0. Find every pin

```sh
grep -rn '"=[0-9]\|version = "=' --include=Cargo.toml . | grep -v '^./target' | grep -v suite/
sed -n '/ignore:/,/groups:/p' .github/dependabot.yml
grep -rhoE 'tool: [a-z0-9-]+@[0-9.]+' .github/workflows | sort -u
grep -rn 'cargo install\|--version' .github/workflows scripts ui_web/build.sh | grep -v '^#'
grep -rhn '^FROM' Containerfile* deploy/Dockerfile; grep -rn 'image:' deploy/ .github/workflows
cat ci/libreoffice-image rust-toolchain.toml fuzz/rust-toolchain.toml
grep -n 'rust-version' Cargo.toml */Cargo.toml
cargo update --workspace --dry-run --verbose 2>&1 | grep -i 'available'  # held in Cargo.lock
```

`suite/`'s exact pins are the meta-package's own version and are not pins in this sense. Anything
else found this way that looks deliberately held counts as a pin, for example a `<` bound or a
comment saying "held".

## 1. For each pin: reason, condition, upstream

1. **Reason.** Read the comment beside the pin, and `git log -S'<the pinned line>'` for the
   commit that made it. A pin with no written reason is a finding: write the reason down or lift
   the pin.
2. **Condition.** What has to happen upstream for the pin to go. Examples: krilla-svg released on
   a newer usvg; krilla on a newer skrifa; a tool's fix released; a regression fixed.
3. **Upstream now**:
   - Crates: `cargo info <crate>` gives the newest version. For what a version depends on,
     `cargo info <crate>@<version>` or its `Cargo.toml` on docs.rs, or crates.io's
     `/api/v1/crates/<crate>/<version>/dependencies` with a generic `User-Agent`.
   - Tools: `gh release list -R <owner>/<repo> --limit 3`.
   - Images: the registry's tags (`skopeo list-tags` or `podman search --list-tags`) and the
     newest digest for the tag.
   - The fuzz nightly: `fuzz/update-nightly.sh` moves it weekly. Check only that its workflow
     runs green.

Classify each pin:

- **Liftable.** The condition is met, or the reason is gone. Go to step 2.
- **Still held.** The condition is not met. Record what it waits for, and when it was last
  checked, in the comment beside the pin (`.github/dependabot.yml` or the `Cargo.toml` line),
  not in a separate list.
- **Stale reason.** The reason no longer describes the code, for example a crate that is no
  longer used or a comment naming the wrong versions. Fix the comment or lift the pin.

## 2. Lift what can be lifted

One pin, or one group that must move together (krilla, krilla-svg, usvg, resvg, skrifa,
harfrust), at a time:

1. Bump the version, and the `ignore` rule if there is one: delete the rule, or narrow it to the
   versions still held back.
2. `cargo update -p <crate>`; read what else the lockfile moved.
3. Run the gates in `CLAUDE.md`, *Commands*:
   - `cargo test --no-fail-fast`;
   - clippy and `cargo doc` for every target whose dependency tree the crate is in
     (`cargo tree -i <crate> -e normal --target all`);
   - fmt.

   For the font and PDF group, also run `print/tests/screen_is_paper.rs` and
   `print/tests/user_guide.rs`. A changed raster is a finding to look at, not a test to
   re-bless.
4. `core/tests/third_party.rs` rewrites the licence list. Commit it with the bump.
5. Then:
   - **Green, and no behaviour someone using grind would see changes**: commit as
     `Dependencies: <crate> <old> → <new>, <why it was held and what cleared it>`, and push.
   - **The new version needs code changes**: small and mechanical changes are made in the same
     commit. Anything larger is reported with the errors and an estimate, and the pin stays.
   - **Behaviour changes** (rendering, a different PDF, an oracle answer): show the user what
     changed, and ask.

The oracle image (`ci/libreoffice-image`) is never moved silently. A new LibreOffice changes what
loops C, D and E expect, so report the newer version and let the user decide when.

## 3. Audit the Dependabot configuration

- **Coverage.** Every manifest has an ecosystem entry:
  - Cargo at `/` and at `/fuzz` (its own lockfile);
  - npm at `editors/vscode`;
  - `github-actions`;
  - `docker` for `Containerfile*` and `deploy/Dockerfile`, which hold base-image tags.

  A missing entry is a finding with the lines to add. Tool versions in `tool:` and
  `cargo install --version` lines are outside Dependabot; step 1 covers them.
- **Ignore rules.** Each has a reason, the condition that lifts it, and a reminder of where to
  look. Remove a rule that matches nothing in the tree. A rule whose condition is met was lifted
  in step 2.
- **Stuck pull requests.** `gh pr list --author 'app/dependabot' --json
  number,title,createdAt,statusCheckRollup`:
  - a PR older than two weeks, or one with red checks, is a finding: why it is stuck, and
    whether to fix, merge or close it;
  - a red PR that the gates prove harmless after a small fix: fix it on main and close the PR.

## 4. Commit and report

- One commit per pin lifted or comment corrected, with the evidence (the upstream version and what
  cleared). Stage the paths explicitly. Push.
- A lifted pin someone using grind would notice (a bug fixed, a rendering change they asked for)
  gets a `CHANGELOG.md` line; an internal one does not.
- If a memory note keeps a reminder for a pin, update it when the pin's state changes.

Report one table:

| Pin | Held at | Newest | Waits for | Done |
|---|---|---|---|---|

Under it list the Dependabot findings, and the questions for the user: the oracle image,
behaviour changes, large migrations. Ask those with `AskUserQuestion`, all in one batch.
