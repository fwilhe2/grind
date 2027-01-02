---
name: prepare-release
description: Get main ready for the next release before Actions → Release runs. Compacts and rewrites CHANGELOG.md's Unreleased section, reviews issues/ for what the notes must say, checks Rust, npm, Actions and image dependencies for open CVEs, hunts half-built features and claims the docs make that the code does not keep, says which of the README's pictures would change, and reports a ranked list. Use when the user says prepare, check or get ready for a release, or asks what to do before releasing.
---

# Prepare a release

The release itself is `release.yml` (`CLAUDE.md`, *Releases*); it publishes `## Unreleased` as it
stands. This skill makes main worth releasing first: it reads, measures and reports, fixes what is
mechanical, and leaves decisions to the user.

Work in this order. Each step ends with findings in a running list, each with where it is, what is
wrong, and a proposed fix. Do not fix as you go except where a step says so.

## 0. Where things stand

```sh
git fetch -q && git status -sb                      # clean, nothing unpushed
git describe --tags --abbrev=0                      # the last release
git log --oneline $(git describe --tags --abbrev=0)..HEAD | wc -l
gh run list --branch main --limit 20 --json name,conclusion,headSha \
  --jq '.[] | select(.name != "Runner retry") | "\(.headSha[0:8]) \(.name) \(.conclusion)"'
gh run list --workflow release.yml --limit 3        # the last dry run, and whether it passed
```

A red push check on main blocks the release (`release.yml` refuses); it is finding one. If a
workflow the release calls changed since the last dry run, a dry run is a finding too.

## 1. Rewrite `## Unreleased`

Read the whole section, and the commits since the tag (`git log --format='%h %s'`), then rewrite
it in place. The rules are `CLAUDE.md`'s, *Conventions*:

- **One entry per change a user notices**, in their words: no crate names, paths, R-ids, function
  names or internals. A `doc/…` link only where the user needs the page (`doc/wasi.md`).
- **Merge what one feature grew commit by commit.** A feature that landed in eight commits is one
  entry, with nested bullets when it has parts (as *Breaking changes* does for settings). The same
  change in several clients is one entry naming them all, not one per client.
- **Fixes to something new in this release are not fixes.** A bug introduced and fixed since the
  tag never reached a user: fold it into the feature's entry or drop it. Check with
  `git log -S` or the tag's `CHANGELOG.md` whether the feature existed at the tag.
- **Each entry says what is true now**, then, for a fix, what it did before, in one short
  sentence. No history of the work.
- **Under the right heading**, because the headings decide the version. Hold every line, not only
  the new ones, against the questions in `CLAUDE.md` (*Conventions*, "The heading of a release
  note decides the version"), reading the commit where the line alone does not answer them. In
  doubt it is *Breaking changes*, with what to do instead. Each line moved is a finding.
- **Missing entries**: a commit since the tag that a user would notice and that has no line is a
  finding; write the line.
- **False entries**: hold every claim against the code and `doc/feature-matrix.md`. "In every
  window" with a ○ in the matrix, a command that is not in `--help`, a key that is not bound: fix
  the entry or report the gap.

Then the changes that came without a test, with the reason each gives. One that reads as an excuse is a
finding:

```sh
git log --grep='^No-Test:' --format='%n%h %s%n%b' $(git describe --tags --abbrev=0)..HEAD | grep -E '^([0-9a-f]{8} |No-Test:)'
```

Check `scripts/release-notes.py` still reads it:

```sh
python3 -I -c "import importlib.util,pathlib;s=importlib.util.spec_from_file_location('r','scripts/release-notes.py');m=importlib.util.module_from_spec(s);s.loader.exec_module(m);l=pathlib.Path('CHANGELOG.md').read_text().splitlines();a,b=m.section(l);print(m.notes(l[a:b]))"
```

Then the version the release will compute, and the lines that decide it:

```sh
scripts/release-notes.py next
```

Show the user the rewritten section and that version, then commit it on its own (`Release notes: …`).

## 2. Issues

For every file in `issues/`:

- **Ticked boxes since the tag** (`git log -p $(git describe --tags --abbrev=0)..HEAD -- issues/`)
  are shipped work: each needs its changelog line, and a feature shipped partly needs its limit
  said in that line ("only the GNOME window…").
- **Deleted issues since the tag** (`git log --diff-filter=D --name-only … -- issues/`): the
  feature they tracked is in the notes.
- **Open boxes on something already user-visible** — half a feature reachable from a menu, a CLI
  verb with a documented gap — are findings: finish, hide or say so in the notes.
- **An issue that is a bug users hit** and is small: propose doing it before the release.
- **Stale issues**: boxes the code already satisfies get ticked; an issue with every box ticked
  gets deleted (in a commit of its own).

## 3. Dependencies and CVEs

Run the `audit-pins` skill first (`.claude/skills/audit-pins/SKILL.md`): every exact version,
Dependabot `ignore` rule, workflow tool version and image held back is checked against what its
reason waits for, and lifted when that has cleared. A pin it reports as still held goes on this
release's list only when a vulnerability is involved. A missing Dependabot ecosystem or a stuck
Dependabot pull request is a finding here too.

The goal is no known advisory in what ships. Run each, and read what it reports before calling it
relevant: an advisory against a crate only a test, `build.rs` or a dev-tool uses is lower than one
in a shipped binary (`cargo tree -i <crate> -e normal --target all` says which).

```sh
gh run list --workflow deny.yml --branch main --limit 1 --json conclusion,createdAt,url \
  --jq '.[] | "\(.conclusion) \(.createdAt) \(.url)"'   # RustSec against Cargo.lock (deny.toml)
cargo update --dry-run --workspace 2>&1 | grep -i updating | head -40   # semver-compatible updates
gh pr list --author 'app/dependabot' --json number,title,statusCheckRollup \
  --jq '.[] | "\(.number) \(.title)"'               # open Dependabot PRs: merge, or say why not
(cd editors/vscode && npm audit --omit=dev 2>&1 | tail -20)
grep -rhn '^FROM' Containerfile* deploy/Dockerfile     # base images: tags, and whether pinned
```

- `deny.yml` runs on every push and weekly. Read its latest run on main; if it is older than
  `Cargo.lock`'s last change or red, open its log. It fails on a vulnerability and on a newly
  unmaintained crate. An unmaintained one already decided is in `deny.toml`'s `ignore` with its
  reason (rustybuzz and ttf-parser, through krilla and usvg): "can wait" unless a maintained
  successor drops in. A vulnerability is not.
- Dependabot *alerts* are off for this repository, so the API answers 403; Dependabot *updates*
  (`.github/dependabot.yml`) still open PRs, and `deny.yml` is the advisory check.
- A fixed version exists: update it (`cargo update -p <crate> --precise <v>`), run the tests and
  every gate, commit (`Dependencies: <crate> <v> for RUSTSEC-…`). `core/tests/third_party.rs`
  regenerates the licence list; commit that with it.
- No fix exists, or the fix needs a major bump: a finding, with the advisory, what in grind reaches
  the affected code, and whether grind's use is exposed (grind reads untrusted documents, so a
  parser's advisory matters; R12 means a network crate's usually does not).
- Pins on purpose: `.github/dependabot.yml`'s `ignore` entries and the memory notes (usvg/resvg
  held for krilla-svg) — check whether the reason still holds.
- A security fix a user would want to know about gets a *Fixes* line: "Updated X, which could …
  when opening a crafted file."

## 4. Half-built features

Look for what is reachable but not finished, and for docs that promise what code does not keep:

```sh
grep -rn 'TODO:' --include='*.rs' . | grep -v target          # reported and not reproduced
grep -rn 'ponytail:' --include='*.rs' . | grep -v target       # known ceilings: still acceptable?
grep -rnE 'todo!\(|unimplemented!\(' --include='*.rs' . | grep -v target
grep -rn '○' doc/feature-matrix.md | head -60                   # gaps by client
git diff $(git describe --tags --abbrev=0) -- doc/feature-matrix.md   # what moved, what did not
```

- **New since the tag and uneven across clients**: a feature that went ● in some columns and
  stayed ○ in others is fine if the notes say so; a menu item that opens nothing, or a command
  that errors on every document, is not.
- **A `TODO:` that asks for a check** ("ask the reporter", "unchecked whether LibreOffice…"): do
  the check if it can be done here (a `soffice` render, a test), or list it.
- **Parity**: `cargo test -p grind-cli --test parity` and `--test simplicity` pass, and every new
  `App` method has its row in `doc/cli-parity-*.md`.
- **Examples**: a capability added since the tag has its line in `examples/sample-*.sh`.
- **User guide**: every user-visible change since the tag is in `doc/user-guide.fodt` (edited only
  through `grind text`, `CLAUDE.md`), and `text/tests/exported_docs.rs` and
  `print/tests/user_guide.rs` pass.
- **README**: never edit it. If it names something removed, renamed or still missing, quote the
  line in the report for the author.

## 5. Other useful checks

- **Everything green locally, not just the default members**: `cargo test --workspace
  --no-fail-fast` (fail-fast hides later crates), every clippy and `cargo doc` line from the
  workflows for every target (`grep -rn 'cargo clippy\|cargo doc' .github/workflows/`),
  `cargo fmt --all --check`, `reuse lint`. Known environmental failures (xlsx `loop_d` against a
  system `soffice`) are named, not ignored silently: rerun with `scripts/soffice-tests.sh`.
- **The loops that need a checkout**, with `GRIND_LO_CORPUS=~/code/scratch/libreoffice` and
  `--release`: `print/tests/incremental.rs`, `print/tests/screen_is_paper.rs`,
  `text/tests/loop_f.rs`, and loop C with the pinned oracle
  (`PATH=$PWD/scripts/soffice-docker:$PATH cargo test -p grind-text --test roundtrip`).
- **Saving after an edit across the corpus**: type one character into each `sw/qa` document and
  save. A refusal saying "this is a bug" is a release blocker; the rest, grouped by what they
  refuse, are the ranking for compatibility work.

  ```sh
  cargo build -q --release -p grind-cli
  S=$(mktemp -d); find ~/code/scratch/libreoffice/sw/qa -name '*.odt' | while read -r f; do
    cp "$f" "$S/t.odt" || continue
    r=$(timeout 20 target/release/grind text type "$S/t.odt" p1+0 x 2>&1 >/dev/null | head -1)
    [ -n "$r" ] && printf '%s\t%s\n' "$(basename "$f")" "$r"
  done > "$S/refused.tsv"; wc -l < "$S/refused.tsv"; grep 'this is a bug' "$S/refused.tsv"
  ```

  Never point such a loop, or any writing command, at `README.md`.
- **Messages a user sees**: refusals read as sentences, with no internal prefix, crate name or
  `Debug` output; `--help` has no `doc/` references or R-ids (`CLAUDE.md`).
- **The README's pictures**: `scripts/screenshots.sh --compare` photographs every shell shown in
  `images/` from the checkout and says, for each picture, whether it would change (Linux, a few
  minutes; it starts the Windows of `scripts/windows-vm.sh`). Look at each `CHANGED` one in
  `screenshots/compare/` (old, new, what differs) and say in the report what changed and whether a
  commit since the last pictures explains it: one that none explains may be a drawing bug. Name what
  was `NOT CHECKED` and why. **Never replace them unasked**: `--images` does it, once the user says so.
- **clerk** (`../clerk`): a public item removed or changed since the tag that clerk calls is named
  in the report, so the next `cargo update -p grind-open` there is expected to need work.
- **Version and packaging**: main carries `-dev`, nobody bumped it by hand
  (`git log -p … -- Cargo.toml | grep '^[-+]version'`; going to 1.0 is the exception), and `cli/tests/packaging.rs` passes.

## 6. Report

Start with the version the release will compute and what decides it (`scripts/release-notes.py next`,
run again if the section changed since step 1). Then one ranked list, most important first:

1. **Blockers**: red CI, a save that refuses itself as a bug, an advisory in a shipped parser with a
   fix available, a changelog claim that is false.
2. **Should do**: small bugs from issues, half-built features to finish or hide, missing guide or
   changelog lines.
3. **Can wait**: compatibility rankings, `TODO:` checks that need a person, issues for after.

Then the README's pictures (step 5): which would change, and why, or that none would.

Each item: what, where (`file:line`), and the proposed fix in a sentence. Say what was done already
(the changelog rewrite, dependency updates, ticked boxes) with commit hashes. Then ask which of the
rest to do; do not start them unasked.

Commits follow the repository's rules: explicit paths, the default git identity, pushed at once,
no commits before 18:00 on weekdays (check `date`), and an issue's boxes ticked in the same commit
as its work.
