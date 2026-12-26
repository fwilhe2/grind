<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Public items no other crate names are not public

## Problem

"No `pub` without an outside caller" (`doc/simplicity.md` rule 4) is held by the compiler for items
that cannot be reached from outside: every library crate has `#![warn(unreachable_pub)]`. Nothing
finds an item that *can* be reached and that no other crate names. A search by name on 2026-12-25
found about 65 in `sheet` and 33 in `text`.

Such a `pub` tells a reader that other crates depend on it, and hides dead code: the compiler does not
report an unused item that is public.

## Proposal

Go through the two lists, make each item `pub(crate)`, and delete what the compiler then calls dead.

## To do

- [x] The items in `sheet`, checked against `../clerk`, which uses these crates, before one is
      changed.
- [x] The items in `text`, the same, and in the other libraries. What is left public and unnamed is
      a type that a public function takes or returns.
- [ ] Decide on clippy's `allow_attributes`, which asks for `expect` in place of `allow` and so
      reports an exception that is no longer needed. On 2026-12-26 three of 27 were not.
