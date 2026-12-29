---
name: audit-code
description: Audit existing code against the repository's design rules, above all that the shells (GTK, terminal, browser, Windows, macOS) and the CLI hold no business logic and every decision lives once in the core crates; then simplicity, least surprise, established patterns and Rust idioms. Takes a crate, path, feature or commit range, or the whole tree; reports verified, ranked findings and changes nothing unless asked to fix. Use when the user asks for a code audit, an architecture or design review, a check for logic in the UI or duplicated between shells, or whether code is simple, idiomatic or in the right place. Not for hunting bugs in a diff (code-review) or for issue files (tidy-issues).
---

# Audit the code

One question comes before all others: **is this decided in the right place?** A shell draws, and
forwards events. Everything that could be right or wrong without a window belongs in the core, as
far as reasonably possible. After that: is it simple, does it do what its name says, and is it
written the way the rest of the tree is?

An audit reports. Change code only when the user asked for fixes (step 6). Work alone; do not
spawn agents unless the user asks for them.

## 0. Scope and rules

The argument is a crate, a path, a feature ("filtering", across every client) or a commit range.
Without one, audit the whole tree: run every search in step 1, then read in depth where they
point, and say in the report what was not read.

Read first, since they decide what counts as a finding:

- `CLAUDE.md`, *Architecture* and *Conventions*.
- `doc/simplicity.md`: the rules, and under phase 4 what is still in the shells **and why**.
- `doc/rust-idioms.md`: §2 is what to write, §3 what was considered and turned down.
- The `doc/*-shell.md` of each shell in scope, for the differences chosen on purpose.
- `ls issues/`, and `git status -sb`: uncommitted work is somebody's, so audit around it.

## 1. Logic in the shells

The shells are `ui_*/`, the browser's `index.html` and `worker.js` included. `cli/` is a shell too:
it parses arguments, calls the core and prints.

**The test.** Ask of each branch, constant and computation in a shell:

1. Would another client have to give the same answer? Then it is a decision, and the core's.
2. Could a test check it with no window, given only the document and the input? Then it can live
   in the core, whether or not a second client has it today.
3. Does it exist only because of this toolkit, this platform's conventions or this screen? Then it
   is the shell's.

| The core's | The shell's |
|---|---|
| What a value, format, style, address or formula means, and how it is spelled | Which font, brush or widget shows it |
| Parsing and validating what somebody typed | The entry it was typed into |
| Which cells or blocks a command acts on, and whether it applies | Showing the command enabled or disabled |
| Defaults, limits, the choices a dialog offers and their order | The dialog's layout |
| What a change does, as one undo step | Calling one method for it |
| Selection, caret, edit mode, what a key does to them | Turning a toolkit event into the portable key |
| Sentences about the document (a count, an error, what was skipped) | Where the sentence appears, and its shortcut's spelling |
| Geometry that follows from the document | Device pixels, scrolling, animation, focus |
| Opening, saving, recovery, what would be lost | The file picker |

**Search.** Each hit is a place to read, not a finding:

```sh
UIS="ui_sheet_gtk/src ui_text_gtk/src ui_tui/src ui_web/src ui_win32/src ui_mac/src"

# The same lines in two clients: the strongest evidence there is.
python3 .claude/skills/audit-code/scripts/shared_lines.py

# Taking a cell's value apart, or asking whether text is a formula.
grep -rnE --include='*.rs' 'CellValue::[A-Z]' $UIS cli/src
grep -rnE --include='*.rs' "starts_with\('='\)|strip_prefix\('='\)" $UIS cli/src

# Several changes for one gesture: is it one undo step, and one method in the core?
grep -rnE --include='*.rs' 'app\.(set_|apply|insert|delete|clear)' $UIS cli/src

# The same function or constant under one name in several shells.
for d in $UIS; do grep -rhoE --include='*.rs' '\b(fn|const) [A-Za-z_0-9]+' $d | sort -u; done |
  sort | uniq -c | awk '$1 >= 3' | sort -rn
```

Copies that have drifted apart share no lines and matter most, because one of them is wrong. For a
feature in scope, read it in every client side by side: same condition, same limit, same words,
same edge cases?

Examples from this tree, to calibrate (look before citing one; it may be gone):

- `show_value` in the GTK spreadsheet and in the terminal both turn a `CellValue` into words, and
  an empty one is `""` in one and `(empty)` in the other. The spelling is the core's. Whether an
  empty preview needs a word is a question each shell may answer.
- `replaced` in the Mac's and in Windows' `notice.rs` build one sentence twice, apart from ⌘Z and
  Ctrl+Z. The sentence is the core's, the shortcut an argument.
- Aligning right when `matches!(value, CellValue::Number(_))`, where `grind_sheet::look::align`
  already answers it with the style taken into account.

**Which crate it goes to.** `grind-sheet` or `grind-text` for a decision about that document type,
`grind-open` for opening, saving and recovery, `grind-print` for pages and fonts, `grind-core` only
for what no document type's vocabulary touches (R8). First look whether the core already answers:
`grep -rn 'pub fn' sheet/src text/src core/src open/src`. A shell ignoring an existing answer is
the most common finding and the cheapest fix.

**Not findings:**

- Differences a shell document chose, platform conventions, and what `doc/simplicity.md` lists as
  left with its reason. Challenge the reason only with evidence that it no longer holds.
- Toolkit code shared by the two GTK windows (the script lists it apart). It is duplication, but
  its remedy is not the core.
- A match over the core's enum that picks a colour, an icon or a widget per variant.
- Logic in `#[cfg(test)]` and in the `--render-to` and drive harnesses.

## 2. The core's side of the line

- A core crate knows no toolkit, platform or client: no `cfg(target_os)` that decides behaviour, no
  shortcut's spelling, no parameter only one shell could fill in.
- The rules under *Architecture* hold: reads through `get_viewport`, an action returns its inverse,
  `mutate` leaves the state untouched on `Err`, every `*_file` has a `*_bytes` twin.
- What a shell needs is one call that returns the answer. Three getters and a rule for combining
  them in a comment is logic waiting to be copied five times.
- What a GUI can do, the CLI can do through the same method (R9).

## 3. Simplicity and least surprise

- **One concept, one place, one job.** Two ways to do one thing; a migration with its old path left
  in; an option nobody needs; a layer that only passes calls on; a trait with one implementation.
- **A name says what happens.** A getter that changes something, a `bool` nobody can read at the
  call site, an `Err` or a fallback that swallows what the caller had to know, a function that
  answers differently from its sibling for the same input.
- **The same thing is done the same way.** Before calling a shape wrong, see how its neighbours do
  it. The odd one out is the finding, or the neighbours are and that is one finding, not twenty.
- **Established patterns, where the problem is theirs.** This tree's own come first: an action and
  its inverse for a change, a viewport for a read, an observer for a push, a list of marks for a
  drawing, a pure function from state to answer. Name a pattern only when it removes something; one
  that adds an abstraction for a single user is itself a finding.
- **Deciding and drawing in one function** cannot be tested. A function that returns what to draw,
  and one that draws it, can.

## 4. Rust idioms

Clippy's pedantic group already holds much of this, so look for what it cannot see:

- `doc/rust-idioms.md` §1 and §2: byte offsets, and older spellings that came back.
- States that cannot happen but can be written: `bool`s that exclude each other, an `Option` that is
  always `Some` after a point, a `String` or `usize` where an enum or a type of its own would do.
- A wildcard `_` over our own enum, where a new variant should fail to compile.
- `unwrap` and `expect` on anything a file, a user or a platform supplies.
- Cloning to quiet the borrow checker, `Rc<RefCell<…>>` where ownership would do, a guard held
  across a callback (§4 there).
- `pub` without an outside caller, `unsafe` without need, a comment that repeats the code or tells
  its history.

Never report what §3 there turned down, or a lint the root `Cargo.toml` allows.

## 5. Verify, rank, report

Before a finding goes in the report, open every place it names, read the callers, and try to
refute it:

- Is the difference deliberate? The comment beside it, `git log -S'<line>'`, the shell's document.
- Does an open issue, a `TODO:` or a `ponytail:` already own it? Then name that and move on.
- Does the core have the answer already, and does it agree with the shell's in every case?
- Would the fix leave less to know than before? If not, drop it.

Rank by what it costs:

1. **Clients disagree**: the same input gives different answers today. Give the input and both.
2. **A decision in a shell**: held in two clients or more, then held in one but testable without it.
3. **A surprise**: code that will mislead the next person to change it.
4. **Complexity** that can be deleted, then **idiom**.

Report in the reply:

- A sentence or two first: how well the boundary holds, and the finding that matters most.
- A numbered list, in rank order. Each finding has its places as `file:line`, what is decided
  there, why it is wrong in terms of the rule, and the fix: the crate, the function's name and
  signature, and what each shell deletes. Add the size: small, medium, or an issue of its own.
- What was audited and came out clean, what was not read, and what was considered and dropped where
  a reader would otherwise ask.

One root cause is one finding, however many places show it. Leave out taste: a short list that is
right beats a long one. Finding nothing is a result, so say so.

Then offer the next step: fix the small ones, and file the large ones with `/new-issue`.

## 6. Fixing, when asked

- One finding per commit, the behaviour unchanged unless clients disagreed. Where they did, take
  the answer the ODF rules or the documents give; ask when neither does.
- The core first, with a test that needs no window. Then every shell moves to it **in the same
  piece of work** and its copy is deleted: a core function beside five remaining copies is a sixth
  copy.
- A drawing change is proved by byte-identical `--render-to` frames from before and after.
- Lower the ceilings in `cli/tests/simplicity.rs` that the change lowers; never raise one.
- New public methods on an `App` go in `doc/cli-parity-*.md` (`cli/tests/parity.rs`). Check clerk
  before removing a public item (`CLAUDE.md`, *Outside this repository*).
- Run the gates in `CLAUDE.md`, *Commands*, for every target touched: the Windows and Mac shells
  type-check from Linux, but `cargo test` alone builds neither.
- Add a `CHANGELOG.md` line only where someone using grind would notice, which a disagreement
  resolved usually is. Say which windows were checked only by the compiler.
- Commit and push as `CLAUDE.md` says, staging paths explicitly.
