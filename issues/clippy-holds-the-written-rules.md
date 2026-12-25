<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Two rules that are only written down are held by a lint

## Problem

`CLAUDE.md` and `doc/simplicity.md` state rules that nothing checks, and the code has drifted from
two of them.

- **"An `#[allow]` carries a `reason`"** (`CLAUDE.md`, *Conventions*). 27 of 70 carry none. Among
  them are twelve `too_many_arguments`, five of those in `sheet/src/odf/write.rs`, and three
  `large_enum_variant`.
- **"No `pub` without an outside caller"** (`doc/simplicity.md` rule 4). The compiler's
  `unreachable_pub` names 344 items in the library crates that say `pub` and cannot be reached from
  outside: `docx` 97, `sheet` 62, `server` 45, `xlsx` 42, `print` 37, `grammar` 28, `lsp` 21, `text` 8,
  `ooxml` 4. `cli/tests/simplicity.rs` counts `pub mod` and nothing below it.

Neither breaks anything. A `pub` that is none tells a reader that other crates depend on it, and
hides dead code: the compiler does not report an unused `pub` item.

## Proposal

Both lints go into `[workspace.lints]`, each in the commit that makes the code clean of it, as the
allowed pedantic lints are taken off one by one:

- `clippy::allow_attributes_without_reason`: write the 27 reasons, or remove the `allow` where the
  code no longer needs it. Clippy's `allow_attributes` would go further and ask for `expect`, which
  reports an exception that is no longer needed; decide that separately.
- `unreachable_pub`: the compiler suggests `pub(crate)` for each. What the compiler then calls dead is
  deleted.

## To do

- [ ] The 27 reasons; the lint on; every target clean, since Windows, macOS, GTK and wasm are linted
      apart.
- [ ] `unreachable_pub`, a crate per commit, starting with `docx`; then the lint on.
- [ ] Delete what turns out to be unused.
- [ ] Reachable `pub` items no other crate names: a search by name found about 65 in `sheet` and 33 in
      `text`. Check them against `../clerk`, which uses these crates, before removing one.
- [ ] `doc/rust-idioms.md` lists both lints.
