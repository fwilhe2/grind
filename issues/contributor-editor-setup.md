<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Working on grind in VSCodium and Helix is set up and checked

## Problem

Nothing in the repository sets up an editor for working on grind's own Rust code:

- `.vscode/` serves people writing `.grind` and `.rhai` (`doc/editor-setup.md`): file
  associations, snippets, and two recommendations, `kdl-org.kdl` and `rhaiscript.vscode-rhai`
  (`.vscode/extensions.json`). It has no rust-analyzer settings, tasks or launch configurations.
- `.devcontainer/devcontainer.json` recommends `rust-lang.rust-analyzer`, but VSCodium cannot open
  a dev container: the extension that does is Microsoft's.
- rust-analyzer runs `cargo check` by default, while CI gates on `cargo clippy` with the pedantic
  group and warnings as errors (`Cargo.toml`, `[workspace.lints]`), so an editor shows less than
  CI refuses.
- rust-analyzer checks one target, the host's. On Linux the Windows and Mac shells' platform code
  (`ui_win32/`, `ui_mac/`) is never looked at unless it is pointed at their targets.
- There is no Helix configuration at all; `doc/editor-setup.md` §7.1 has a block for grind's own
  language server that "has **not been run**".

VSCodium installs from Open VSX, not the Visual Studio Marketplace. Measured on 2026-12-19 through
the Open VSX API: `rust-lang.rust-analyzer` (0.4.3159), `rhaiscript.vscode-rhai` (0.6.6) and
`vadimcn.vscode-lldb` (CodeLLDB, 1.12.3) are there; `kdl-org.kdl` is not, and `v1hz.kdl` (2.1.3)
is the KDL extension that is. So VSCodium cannot install the first recommendation, here or in a
project `grind init` writes (`cli/templates/vscode/extensions.json`,
`cli/templates/repo/readme-common.md`).

grind's own extension works in VSCodium already: `editors/vscode/test/run.sh` with
`VSCODE=/usr/share/codium/codium` passed its four checks in VSCodium 1.143 on 2026-12-19.

## Proposal

Configuration for both editors, kept in the repository, and each piece run once in the real
editor before its box is ticked.

Decisions:

1. **The KDL extension**: recommend one that VSCodium can install. `v1hz.kdl` if it is the same
   extension as `kdl-org.kdl` published under another name, or does the same for `.grind`
   (highlighting KDL 2, which `.grind` is); otherwise the language grind's extension contributes
   is enough and the recommendation goes. Checked in VS Code and in VSCodium.
2. **One `.vscode/`**: the contributor settings go into the existing folder rather than a second
   one, since it is the folder both editors read. It stays MIT (`CONTRIBUTING.md`); the snippets
   and associations stay as they are.
3. **rust-analyzer runs clippy** (`rust-analyzer.check.command = "clippy"`, and Helix's
   `check.command`), so the editor shows what CI refuses.
4. **The host target only** in the configuration. Checking the Windows or Mac shell is a target
   switch (`rust-analyzer.cargo.target`) that the docs show, not a default, since one server
   checks one target.
5. **Debugging through LLDB**: CodeLLDB in VSCodium, `lldb-dap` in Helix. Launch configurations
   for `grind` (a CLI verb on a sample document), `grind-sheet-gtk`, `grind-text-gtk` and
   `grind-tui`, each building with cargo first.

## To do

- [ ] Decision 1: what `v1hz.kdl` is, measured in VSCodium on a `.grind` file; the
      recommendation it leads to, in `.vscode/extensions.json`,
      `cli/templates/vscode/extensions.json` and `cli/templates/repo/readme-common.md`, with
      `doc/editor-setup.md` and `doc/init.md` §3.3 saying which editor installs what.
- [ ] `.vscode/extensions.json` adds `rust-lang.rust-analyzer` and `vadimcn.vscode-lldb`;
      `.vscode/settings.json` sets clippy as the check command. Opened in VSCodium: the
      recommendations install, and a pedantic lint shows in the editor.
- [ ] `.vscode/launch.json`: the four configurations, each started once in VSCodium and stopped
      at a breakpoint.
- [ ] `.helix/languages.toml`: rust-analyzer with clippy; the `grind` and `rhai` languages and
      `grind lsp` from `doc/editor-setup.md` §7.1; a debugger through `lldb-dap`. Run on a real
      Helix: `hx --health rust` and `hx --health grind` find the servers, a lint shows, a
      `.grind` gets completion, and a debug session stops at a breakpoint. §7.1's "has not been
      run" goes for Helix.
- [ ] A contributor section (in `CONTRIBUTING.md`, or a `doc/` page it links): what to install for
      each editor, what the configuration does, and how to check the Windows or Mac shell from
      Linux with rust-analyzer.
- [ ] `REUSE.toml` covers `.helix/` (MIT, like `.vscode/`); `reuse lint` passes.
- [ ] `CHANGELOG.md`: a line for `grind init`'s recommendation, which a user notices; the
      contributor files get none.

## Caveats

- An editor's configuration can break with its next release and nothing in CI notices; each check
  above is a run by hand, once. `editors/vscode/test/run.sh` already runs in VSCodium and could
  become a CI step, but that is another issue.
- Out of scope: VSCodium with dev containers (Microsoft's extension; DevPod is the open-source
  route), other editors (Zed, Neovim, Kate, Emacs), and publishing grind's own extension on Open
  VSX (`doc/init.md` §8, question 3).
- The GTK shells need `libgtk-4-dev` and `libadwaita-1-dev` installed for rust-analyzer to check
  them, as they do for cargo; the contributor section says so rather than leaving them out of the
  workspace.
