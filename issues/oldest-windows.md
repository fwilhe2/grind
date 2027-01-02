<!--
SPDX-FileCopyrightText: 2027 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# grind says which Windows it needs

**Nothing here is decided.** The facts are from 2027-01-02, and the decisions are open.

## Problem

Nothing says which Windows grind runs on. The user guide says "Windows", and the oldest one the program is
run on is the Windows 10 22H2 of `scripts/windows-vm.sh`. CI checks that the executable needs nothing
Windows does not ship (`artifacts.yml`), but not which Windows ships it, so a new call can raise the oldest
version without anybody noticing.

Whether it could run on ReactOS, or on a Windows older than 10, was asked as well.

### What the program needs

Read from the import table of `grind-win32-0.12.3-x86_64.exe` and from the code. None of it was run on
anything older than 22H2.

| What | Used for | Needs |
|---|---|---|
| `WaitOnAddress`, `ProcessPrng` | Rust's standard library, so the command line and the terminal program too | Windows 10 by Rust's own rule since 1.78 |
| `GetDpiForWindow`, `GetSystemMetricsForDpi` | sizes on the screen's scale | Windows 10 1607 |
| `SetProcessDpiAwarenessContext` | the same | Windows 10 1703 |
| `combase.dll` | the `windows` crate's COM objects | Windows 8 |
| the dark mode calls (`ui_win32/src/theme.rs`) | dark menus and scroll bars; looked up, and left out where missing | Windows 10 1809 |

| Windows | What to expect |
|---|---|
| 7, 8, 8.1 | Does not start; needs the special build below |
| 10 before 1703 | The window does not start |
| 10 1703 to 1803 | Should start, without all of the dark mode |
| 10 1809 | Should be complete. Enterprise LTSC 2019 is this version, supported [until January 2029](https://learn.microsoft.com/en-us/answers/questions/5882561/windows-10-enterprise-2019-2021-end-of-life) |
| 10 22H2 | What is run today |

### ReactOS

- The newest release, [0.4.16 of August 2026](https://github.com/reactos/reactos/releases), is offered as a
  32-bit build only. Its CI builds a 64-bit port as well; no released build of it was found. grind ships
  for x64 and arm64.
- Today's executable cannot start on either: `WaitOnAddress` is in none of ReactOS's `kernel32`, `kernelbase`
  and `ntdll`.
- By default ReactOS gives programs the functions of Windows Server 2003 (`DLL_EXPORT_VERSION` is `0x502`).
  Its CI also makes debug builds with Vista's (`0x600`).

| Step | Effort | Known |
|---|---|---|
| Compile for 32-bit | Small | `cargo check` for `i686-win7-windows-msvc` stops at 13 type errors, all in `ui_win32`: window styles are `i32` there |
| Build for Rust's Windows 7 targets | Small to medium | `x86_64-win7-windows-msvc` passes `cargo check` as it is; not linked or run. It needs nightly Rust with `-Zbuild-std`, and another way to the three scale calls and `combase.dll` |
| Start on the released ReactOS | Large | Rust's Windows 7 library uses locks Vista brought, which that build does not export: it takes a forked standard library |
| Draw and work properly | Unknown | Nothing was run there |

**For it**: an independent, open suite on an independent, open system, and a 32-bit build would serve old
32-bit PCs too. **Against it**: ReactOS is alpha, the Windows 7 targets are
[tier 3](https://doc.rust-lang.org/rustc/platform-support/win7-windows-msvc.html), which Rust's own CI does not
test, and it is one more build to make, test and ship for very few people.

## Proposal

Name the oldest Windows, write it where people look, and let CI hold it.

Decisions:

1. **Which one.** 1809 is the oldest with everything the window does, and is still supported in its LTSC
   edition. 22H2 is the one that is tested, and leaves the LTSC editions out. The Mac shell's rule is that a
   floor that is never run is a claim that is never checked (`.cargo/config.toml`), so 1809 wants a run on
   1809 first. That takes an older Windows image with Microsoft's licence terms, which needs the author's yes.
2. **ReactOS, Windows 7 and 32-bit**: left out with the reason in `doc/not-doing.md`, or an experiment with an
   end date. Leaving them out now and looking again when ReactOS releases a build with Vista's functions is
   the recommendation.
3. **What an older Windows gets**: the installer refuses it, the program says so, or nothing is said.

## To do

- [ ] Take the three decisions.
- [ ] If it is 1809: run the window there once, in `scripts/windows-vm.sh`, and write down what was seen.
- [ ] The user guide's table of programs and its install section, `doc/windows-shell.md`, and the installer
      if it is to refuse.
- [ ] A check beside the import check in `artifacts.yml`: a list of the functions imported from Windows, which
      fails when one is added, so that somebody looks up which Windows has it.
- [ ] The answer on ReactOS, Windows 7 and 32-bit in `doc/not-doing.md`, with what would reopen it.
- [ ] `CHANGELOG.md`.

## Caveats

- **Rust moves the floor too.** A new toolchain may need a newer Windows, and Dependabot merges those by itself;
  the list of imports would show it.
- **The command line and the terminal program have a lower floor** than the window. One number for all is
  simpler to say.
- **A function looked up while running** is not in the import table, so the check does not see it.
