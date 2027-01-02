---
name: free-disk
description: Free disk space by deleting cargo's build folders, through scripts/free-disk.py, which decides what goes. Use when the user says the disk is full, asks to free space or to clean target/ or the cargo caches, when a build or test fails with "No space left on device", or when df shows /home above 90% after long work.
---

# Free disk space

`scripts/free-disk.py` decides what goes: only folders with cargo's own lock file in them, and none
that is in use or has a git checkout inside. Never delete in `target/` by hand instead: worktrees
and measurements are kept there too.

1. If the user asked for space, or a build ran out of it, run it. Otherwise run it without
   `--delete` and say what it would free.

   ```sh
   scripts/free-disk.py --delete
   ```

   Hundreds of gigabytes take minutes: run it in the background, with nothing building meanwhile.
2. Report its last two lines, and each folder it kept with the reason.
3. If the disk is still above 80%, look for what else is large and report it. Do not delete it
   without a yes:

   ```sh
   du -xh --max-depth=1 target ~/.cache ~ 2>/dev/null | sort -rh | head -20
   docker system df
   scripts/free-disk.py ..          # the build folders of the projects beside this one; lists only
   ```

The next build starts from nothing and takes minutes longer. Say so.
