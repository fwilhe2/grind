#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2027 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Delete cargo's build folders, and nothing else.

  scripts/free-disk.py                     # list them with their sizes; deletes nothing
  scripts/free-disk.py --delete            # delete them
  scripts/free-disk.py --delete ../other   # those below another folder

A build folder is one with cargo's own `.cargo-lock` in it: `debug`, `release`, or a profile's, for
any target. Without a folder named it looks through this whole checkout. It keeps one that cargo is
building in, that a running program was started from, or that has a git checkout inside.
free-disk-test.py tests it.
"""

import argparse
import fcntl
import os
import pathlib
import shutil
import sys

MARK = ".cargo-lock"
LOCKS = (MARK, ".cargo-build-lock", ".cargo-artifact-lock")
HERE = pathlib.Path(__file__).resolve().parent.parent


def build_folders(root):
    for folder, inside, files in os.walk(root):
        if MARK in files:
            inside.clear()
            yield pathlib.Path(folder)
        else:
            inside[:] = sorted(d for d in inside if d not in (".git", "node_modules"))


def measure(folder):
    """The bytes on disk, a hard-linked file counted once, and whether a git checkout is inside."""
    size, seen, git = 0, set(), False
    for at, inside, files in os.walk(folder):
        git = git or ".git" in inside or ".git" in files
        for name in files:
            try:
                stat = os.lstat(os.path.join(at, name))
            except FileNotFoundError:
                continue
            if stat.st_nlink > 1:
                if (stat.st_dev, stat.st_ino) in seen:
                    continue
                seen.add((stat.st_dev, stat.st_ino))
            size += stat.st_blocks * 512
    return size, git


def running():
    """The programs running now, where the system says (`/proc`)."""
    programs = []
    for process in pathlib.Path("/proc").glob("[0-9]*"):
        try:
            programs.append(pathlib.Path(os.readlink(process / "exe")))
        except OSError:
            continue
    return programs


def lock(folder):
    """Cargo's locks on the folder, held until they are closed, or None while cargo has one."""
    held = []
    for name in LOCKS:
        if (folder / name).is_file():
            file = open(folder / name, "rb")
            held.append(file)
            try:
                fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                release(held)
                return None
    return held


def release(held):
    for file in held:
        file.close()


def delete(folder):
    # The locks go last, so that a run cut short leaves a folder the next one still recognises.
    for entry in sorted(folder.iterdir(), key=lambda e: (e.name == MARK, e.name in LOCKS)):
        if entry.is_dir() and not entry.is_symlink():
            shutil.rmtree(entry)
        else:
            entry.unlink()
    folder.rmdir()


def gib(size):
    return f"{size / 2**30:8.1f} GiB"


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("--delete", action="store_true", help="delete them; without it they are listed")
    parser.add_argument("folder", nargs="*", type=pathlib.Path, default=[HERE])
    args = parser.parse_args()
    for root in args.folder:
        if not root.is_dir():
            parser.error(f"{root} is no folder")

    roots = [root.resolve() for root in args.folder]
    before = shutil.disk_usage(roots[0]).free
    total = 0
    for folder in sorted({found for root in roots for found in build_folders(root)}):
        held = lock(folder)
        if held is None:
            print(f"    kept, cargo is building in it: {folder}")
            continue
        size, git = measure(folder)
        if git:
            print(f"    kept, a git checkout is inside: {folder}")
        elif any(program.is_relative_to(folder) for program in running()):
            print(f"    kept, a program in it is running: {folder}")
        else:
            if args.delete:
                delete(folder)
            total += size
            print(f"{gib(size)}  {folder}", flush=True)
        release(held)

    print(f"{gib(total)}  {'deleted' if args.delete else 'to delete, with --delete'}")
    after = shutil.disk_usage(roots[0])
    print(f"{gib(after.free)}  free of {after.total / 2**30:.0f} GiB, {before / 2**30:.1f} before")


if __name__ == "__main__":
    sys.exit(main())
