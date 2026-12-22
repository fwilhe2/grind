// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Writing a file so that a crash leaves either the old one or the new one, never half of one.
//!
//! [`write()`] writes a sibling temporary file, syncs it and renames it over the target, keeping
//! the target's permissions and, for a symlink, replacing the link's target. Ownership, extended
//! attributes and hard links are not kept. Where a rename is impossible — an unwritable directory,
//! or a path that is not a regular file (`/dev/stdout`, a pipe) — it writes in place.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Replace `path` with `bytes`, atomically where the file system allows it.
pub fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    write_bytes(path.as_ref(), bytes.as_ref())
}

fn write_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // A symlink is replaced through, so saving never turns somebody's link into a file.
    let target = match fs::canonicalize(path) {
        Ok(real) => real,
        Err(_) => path.to_path_buf(),
    };
    let existing = fs::metadata(&target).ok();
    if existing.as_ref().is_some_and(|meta| !meta.is_file()) {
        return fs::write(path, bytes);
    }

    let temp = temp_name(&target);
    match write_then_rename(&temp, &target, bytes, existing.as_ref()) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = fs::remove_file(&temp);
            if error.kind() == io::ErrorKind::PermissionDenied && existing.is_some() {
                // The file is ours to write and its directory is not.
                fs::write(path, bytes)
            } else {
                Err(error)
            }
        }
    }
}

fn write_then_rename(
    temp: &Path,
    target: &Path,
    bytes: &[u8],
    existing: Option<&fs::Metadata>,
) -> io::Result<()> {
    // The file is closed at the end of this block, before the rename — Windows will not rename
    // a file that is still open. A block rather than `drop`, which on wasm (where `File` holds
    // nothing to close) is a lint.
    {
        let mut file: File = OpenOptions::new().write(true).create_new(true).open(temp)?;
        file.write_all(bytes)?;
        // WASI has no permissions to set: the new file gets the runtime's default ones.
        if let Some(meta) = existing.filter(|_| !cfg!(target_os = "wasi")) {
            file.set_permissions(meta.permissions())?;
        }
        // Data must be on disk *before* the rename, or a crash can leave the new name on an
        // empty file — the failure this whole module exists to rule out.
        file.sync_all()?;
    }
    fs::rename(temp, target)?;
    sync_directory(target);
    Ok(())
}

/// Make the rename itself durable. Best effort: a directory cannot be opened for this on
/// Windows, and a failure here costs durability across a power cut, not correctness.
fn sync_directory(target: &Path) {
    #[cfg(unix)]
    if let Some(dir) = target.parent() {
        let dir = if dir.as_os_str().is_empty() {
            Path::new(".")
        } else {
            dir
        };
        if let Ok(handle) = File::open(dir) {
            let _ = handle.sync_all();
        }
    }
    #[cfg(not(unix))]
    let _ = target;
}

/// A name beside the target, unique per process and call, and hidden on Unix so a file
/// manager does not show one for the instant it exists.
fn temp_name(target: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = target
        .file_name()
        .map_or_default(|n| n.to_string_lossy().into_owned());
    let unique = format!(
        ".{name}.grind-{}-{}.tmp",
        this_process(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    target.with_file_name(unique)
}

/// What tells this process's temporaries from another's.
#[cfg(not(target_os = "wasi"))]
fn this_process() -> u32 {
    std::process::id()
}

/// WASI has no process ids. The time keeps a temporary that a killed run left behind from
/// standing in every later run's way; `create_new` refuses the rare clash.
#[cfg(target_os = "wasi")]
fn this_process() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("grind-atomic-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn leftovers(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn creates_and_replaces_without_leaving_a_temporary_behind() {
        let dir = scratch("replace");
        let file = dir.join("book.fods");
        write(&file, b"one").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"one");
        write(&file, b"two, longer").unwrap();
        write(&file, b"3").unwrap();
        assert_eq!(
            fs::read(&file).unwrap(),
            b"3",
            "a shorter file leaves no tail of the old one"
        );
        assert_eq!(leftovers(&dir), ["book.fods"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_write_leaves_the_old_file_alone() {
        let dir = scratch("failed");
        let file = dir.join("book.fods");
        write(&file, b"precious").unwrap();
        // A target whose directory does not exist cannot be written, and must not be created.
        assert!(write(dir.join("missing/book.fods"), b"x").is_err());
        assert_eq!(fs::read(&file).unwrap(), b"precious");
        assert_eq!(leftovers(&dir), ["book.fods"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn permissions_survive_and_a_symlink_stays_a_symlink() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = scratch("unix");
        let real = dir.join("real.fods");
        write(&real, b"a").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
        let link = dir.join("link.fods");
        symlink(&real, &link).unwrap();

        write(&link, b"b").unwrap();
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read(&real).unwrap(), b"b");
        assert_eq!(
            fs::metadata(&real).unwrap().permissions().mode() & 0o777,
            0o640
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A regular file is replaced, not rewritten: a new file under the old name.
    #[cfg(unix)]
    #[test]
    fn a_regular_file_is_replaced_by_a_new_one() {
        use std::os::unix::fs::MetadataExt;
        let dir = scratch("inode");
        let file = dir.join("book.fods");
        fs::write(&file, b"old").unwrap();
        let before = fs::metadata(&file).unwrap().ino();
        write(&file, b"new").unwrap();
        assert_ne!(fs::metadata(&file).unwrap().ino(), before);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Only a directory that refuses the temporary sends the write in place; any other failure
    /// is the caller's to hear about.
    #[cfg(unix)]
    #[test]
    fn only_a_refusing_directory_falls_back_to_writing_in_place() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("readonly");
        let long = dir.join("n".repeat(250));
        fs::write(&long, b"old").unwrap();
        assert!(
            write(&long, b"new").is_err(),
            "no room for the temporary's name"
        );
        assert_eq!(fs::read(&long).unwrap(), b"old");

        let file = dir.join("book.fods");
        fs::write(&file, b"old").unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
        // Somebody the directory cannot refuse (root) has nothing to fall back from.
        let refused = File::create(dir.join("probe")).is_err();
        let written = write(&file, b"new");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        written.unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        if refused {
            assert_eq!(leftovers(&dir), ["book.fods", "n".repeat(250).as_str()]);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn something_that_is_not_a_regular_file_is_written_in_place() {
        // `/dev/null` accepts anything and a rename over it would be a disaster.
        write(Path::new("/dev/null"), b"discarded").unwrap();
        assert!(Path::new("/dev/null").exists());
    }
}
