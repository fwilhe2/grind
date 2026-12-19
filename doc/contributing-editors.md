<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Working on grind's code in VSCodium and Helix

The repository carries an editor configuration for working on grind itself, for two editors:
VSCodium (and VS Code, which reads the same folder) and Helix. Both run rust-analyzer with
**clippy** as its check, so the editor underlines what CI refuses — the pedantic group,
`Cargo.toml`'s `[workspace.lints]` — and both debug through LLDB. Writing `.grind` and `.rhai`
is `doc/editor-setup.md`; this page is about the Rust.

Every claim below was run once in the real editor, on 2026-12-19: VSCodium 1.143 with the
extensions from Open VSX, and Helix — its 25.07.1 release, and its `master` for debugging
(§3). Nothing in CI runs an editor, so the next release of either may move something.

## 1. What to install

| | VSCodium | Helix |
|---|---|---|
| Rust | `rustup` with `clippy` | `rustup` with `clippy` and `rust-analyzer` (`rustup component add rust-analyzer`) |
| Debugger | nothing: CodeLLDB brings its own LLDB | `lldb-dap` on `PATH` (Fedora: the `lldb` package) |
| `grind lsp`, for `.grind` and `.rhai` | grind's own extension (`doc/editor-setup.md` §7.1) | `grind` on `PATH`: `cargo install --path cli`, or `target/debug` on `PATH` |
| The GTK shells | `libgtk-4-dev` and `libadwaita-1-dev` (Fedora: `gtk4-devel`, `libadwaita-devel`), as `cargo` needs them | the same |

Without the GTK packages the two GTK crates cannot be built — their build scripts look the
libraries up — so rust-analyzer cannot check them either; that was not tried here, where the
packages are installed.

## 2. VSCodium

Open the repository root. `.vscode/extensions.json` recommends:

| Extension | For |
|---|---|
| `rust-lang.rust-analyzer` | Rust — the release channel from Open VSX was 0.3.3113 |
| `vadimcn.vscode-lldb` | CodeLLDB, the debugger |
| `v1hz.kdl` | `.grind` — `kdl-org.kdl` rebuilt for Open VSX (§2.1) |
| `rhaiscript.vscode-rhai` | `.rhai` |

and lists `kdl-org.kdl` as well, for VS Code. Each editor's registry has one of the two KDL
extensions and not the other; a recommendation the registry does not have is skipped without a
warning: VS Code checks a recommendation's spelling, not its existence (read in its workbench
code).

`.vscode/settings.json` sets `rust-analyzer.check.command` to `clippy`: on every save
rust-analyzer runs `cargo clippy --workspace --all-targets`, and a pedantic lint arrives as a
warning from *clippy* on its line. Measured: `x as u32` on a `u8` showed `cast_lossless`.

`.vscode/launch.json` has four configurations, each building with cargo first and then
starting under CodeLLDB:

| Configuration | Runs |
|---|---|
| `grind info` | `grind info examples/loc/loc.fods` |
| `grind-sheet-gtk` | the spreadsheet on `examples/loc/loc.fods` |
| `grind-text-gtk` | the word processor on `examples/letters/brief-din5008.fodt` |
| `grind-tui` | the terminal shell on `examples/loc/loc.fods`, in the integrated terminal |

Each was started once and stopped at a breakpoint on the first line of its `main`.

**CodeLLDB's first start downloads its adapter.** Open VSX has the extension as one universal
package without LLDB; the first debug session fetches the Linux one from the extension's GitHub
releases, and that first session fails (`spawn …-universal/adapter/codelldb ENOENT`). Reload the
window (*Developer: Reload Window*) and start again. The KDL extension likewise downloads its
language server, `kdl-lsp`, the first time a `.grind` opens.

### 2.1 `v1hz.kdl` is `kdl-org.kdl`

Its Open VSX entry names `kdl-org/vscode-kdl` as its source, and version 2.1.3 of the two is the
same extension: grammar, language configuration and contributions are identical, and the
bundled script differs in one string, an output channel's name. In VSCodium it opens a `.grind`
as KDL 2 — `examples/quote.grind`, with its `#null`s, had no diagnostics, and a block left open
was an error.

## 3. Helix

`.helix/languages.toml` is merged over Helix's own languages when Helix starts in the
repository:

- **rust-analyzer runs clippy**, as above: on a save, `cast_lossless` arrived on its line and in
  the diagnostics picker (`Space d`). `hx --health rust` lists rust-analyzer and `lldb-dap`.
- **A `.grind` is Helix's `kdl` language**, with `grind lsp` as its server: completion,
  diagnostics, hover and inline values, as in `doc/editor-setup.md` §7.1. `grind lsp` answers
  only for `.grind` and `.rhai`, so a plain `.kdl` gets nothing from it. Helix's KDL grammar is
  KDL 1: a `#null` is coloured as an identifier rather than a constant, but nothing is read as
  a comment that is not one.
- **A `.rhai` is a `rhai` language** served by `grind lsp`. Helix has no Rhai grammar, so it has
  no highlighting.
- **Four debug templates** for the `rust` language, the same four programs as VSCodium's,
  each asking for the document to open; Enter takes the example. Helix does not build: run
  `cargo build -p grind-cli` (or the shell's package) first. Then, in a Rust file, `Space G b`
  sets a breakpoint and `Space G l` picks a template. `lldb-dap` has no Rust plugin and says
  so: it stops and steps, but shows a Rust value less readably than CodeLLDB does.

**Debugging needs a Helix newer than 25.07.1.** That release numbers its first request to a
debug adapter 0, where the protocol starts at 1; `lldb-dap` 23 answers by closing the stream,
and Helix reports *Failed to start debug client: server closed the stream*. Helix's `master`
has the fix (helix-editor/helix#14706), and with it the `grind` template stopped at its
breakpoint. Everything else on this page works in 25.07.1.

**Helix after 25.07.1 asks before reading `.helix/`.** Its `master` loads a project's
configuration only once the workspace is trusted: answer *Trust* when it asks, or run
`:workspace-trust`, and start Helix again. Until then it uses its own languages — rust-analyzer
with `cargo check`, and only its own debug templates. After `.helix/` changes, the grant is
stale and `:workspace-trust` is needed again.

## 4. The Windows and Mac shells from Linux

rust-analyzer checks one target, the host's, so on Linux it never looks at `ui_win32/`'s or
`ui_mac/`'s platform code. To work on one, point it at that target while you do.

In VSCodium, in the user settings or an uncommitted `.vscode/settings.json`:

```jsonc
"rust-analyzer.cargo.target": "x86_64-pc-windows-msvc",   // or aarch64-apple-darwin
"rust-analyzer.check.workspace": false,
```

In Helix, under `[language-server.rust-analyzer.config]` in `.helix/languages.toml` itself, and
out of your commits. Your own `~/.config/helix/languages.toml` does not reach it: Helix replaces
that table with the project's whole rather than merging the two.

```toml
check.workspace = false
cargo.target = "x86_64-pc-windows-msvc"
```

`rustup target add` the target first. `check.workspace = false` is what makes it work: clippy
then checks the package of the file just saved, as CI's `cargo clippy -p grind-win32 --target
…` does, where the whole workspace for a foreign target fails in the GTK crates' build scripts.
Measured in both editors with a lint written into `ui_win32/src/gdi.rs`, a file that exists only
for Windows: on save it was underlined, and on the host target it is never looked at.
Take both lines out again when you are done, since one server checks one target; in a Helix
that asks for trust (§3), editing `.helix/` means `:workspace-trust` again.
