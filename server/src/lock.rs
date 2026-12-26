// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which documents a page has open, noted in `.grind/` for the commands that would write over
//! them (`doc/server.md` §6).
//!
//! `open/<id>` names the server and ends by itself unless the page renews it. `serving` is held
//! locked by every server of the directory while its process lives: the system lets go of it with
//! the process, so a crashed server is told from a live one with no process number that another
//! process could have by now.

use std::collections::BTreeMap;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::store::{META, id_in};

/// How long a page's word holds, in seconds. The page renews it every minute, and a browser may
/// stretch that for a tab in the background.
const LEASE: u64 = 180;

#[derive(Serialize, Deserialize)]
struct Note {
    server: String,
    process: u32,
    /// Seconds since the epoch.
    until: u64,
}

/// The server's side: which page has which document open.
pub(crate) struct Open {
    meta: PathBuf,
    /// By page, the document's id and until when its word holds. A page shows one document.
    pages: BTreeMap<String, (String, u64)>,
    /// Kept for its lock.
    _serving: Option<File>,
}

impl Open {
    /// The notes of `root`'s documents. Those a server left that is gone are cleared.
    pub(crate) fn new(root: &Path) -> Open {
        let meta = root.join(META);
        if !is_served(&meta) {
            let _ = std::fs::remove_dir_all(meta.join("open"));
        }
        // Without the lock the notes are taken for a dead server's: a save is then guarded by the
        // version it replaces, as it is against every other program.
        let serving = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(meta.join("serving"))
            .ok()
            .filter(|file| file.lock_shared().is_ok());
        Open {
            meta,
            pages: BTreeMap::new(),
            _serving: serving,
        }
    }

    /// `page` has the document `id` open, and no other.
    pub(crate) fn hold(&mut self, page: &str, id: &str, server: &str) -> std::io::Result<()> {
        let now = now();
        let until = now + LEASE;
        let over = |_: &String, (_, until): &mut (String, u64)| *until <= now;
        let mut left: Vec<_> = self.pages.extract_if(.., over).collect();
        let held = (id.to_owned(), until);
        left.extend((self.pages.insert(page.to_owned(), held)).map(|was| (page.to_owned(), was)));
        for (_, (other, _)) in left {
            self.settle(&other);
        }
        let note = Note {
            server: server.to_owned(),
            process: std::process::id(),
            until,
        };
        let dir = self.meta.join("open");
        std::fs::create_dir_all(&dir)?;
        grind_core::atomic::write(dir.join(id), &serde_json::to_vec(&note)?)
    }

    /// `page` closed `id`; one it does not have open is nothing to close.
    pub(crate) fn close(&mut self, page: &str, id: &str) {
        if self.pages.get(page).is_some_and(|(open, _)| open == id) {
            self.pages.remove(page);
            self.settle(id);
        }
    }

    /// The document is gone, whoever had it open.
    pub(crate) fn forget(&mut self, id: &str) {
        self.pages.retain(|_, (open, _)| open != id);
        self.settle(id);
    }

    /// Take the note of `id` away unless another page has it open.
    fn settle(&mut self, id: &str) {
        if !self.pages.values().any(|(open, _)| open == id) {
            let _ = std::fs::remove_file(self.meta.join("open").join(id));
        }
    }
}

/// Why `path` must not be written now: it is a document of a directory being served, and a page
/// has it open. A sentence for the person, saying what to do.
#[must_use]
pub fn open_in_a_page(path: &Path) -> Option<String> {
    // WASI has no `canonicalize`. A file that does not exist is nobody's.
    let real = (path.canonicalize())
        .or_else(|_| std::path::absolute(path))
        .ok()?;
    let note = (real.ancestors().skip(1)).find_map(|root| note_on(root, &real))?;
    Some(format!(
        "{} is open in the browser, from {} (grind serve, process {}), so nothing was written. \
         Close it there or stop that server, then run this again. A tab that went away without \
         closing it lets go within {} minutes.",
        path.display(),
        note.server,
        note.process,
        LEASE / 60,
    ))
}

/// The note on `path` in the store at `root`, if there is a store and the note holds.
fn note_on(root: &Path, path: &Path) -> Option<Note> {
    let meta = root.join(META);
    let name: Vec<_> = (path.strip_prefix(root).ok()?.components())
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    let id = id_in(root, &name.join("/"))?;
    let note = std::fs::read(meta.join("open").join(id)).ok()?;
    let note: Note = serde_json::from_slice(&note).ok()?;
    // One further off than a lease was written before the clock was set back.
    let left = note.until.checked_sub(now())?;
    ((1..=LEASE).contains(&left) && is_served(&meta)).then_some(note)
}

/// Whether a server of this directory is running. A file system that cannot say leaves it to the
/// note's own end.
fn is_served(meta: &Path) -> bool {
    File::open(meta.join("serving")).is_ok_and(|file| match file.try_lock() {
        Ok(()) => false,
        Err(TryLockError::WouldBlock | TryLockError::Error(_)) => true,
    })
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        /// A store with one document, `trip/costs.fods`.
        fn new(name: &str) -> (Dir, PathBuf, String) {
            let dir =
                std::env::temp_dir().join(format!("grind-lock-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("trip")).unwrap();
            let file = dir.join("trip/costs.fods");
            std::fs::write(&file, "").unwrap();
            let store = crate::store::Store::open(&dir).unwrap();
            let id = store.docs().list().unwrap()[0].id.clone();
            (Dir(dir), file, id)
        }

        fn note(&self, id: &str, until: u64) {
            let note = Note {
                server: "http://127.0.0.1:1/".to_owned(),
                process: 1,
                until,
            };
            let dir = self.0.join(META).join("open");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(id), serde_json::to_vec(&note).unwrap()).unwrap();
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_document_is_held_until_the_last_page_closes_it() {
        let (dir, file, id) = Dir::new("last-page");
        let mut open = Open::new(&dir.0);
        assert_eq!(open_in_a_page(&file), None);
        open.hold("one", &id, "http://127.0.0.1:8080/").unwrap();
        open.hold("two", &id, "http://127.0.0.1:8080/").unwrap();
        let why = open_in_a_page(&file).unwrap();
        assert!(why.contains("http://127.0.0.1:8080/"), "{why}");
        open.close("one", &id);
        assert!(open_in_a_page(&file).is_some(), "two still has it");
        open.close("one", &id);
        assert!(open_in_a_page(&file).is_some(), "and one had closed it");
        // A page that opens another document has closed this one.
        open.hold("two", "000000000000", "").unwrap();
        assert_eq!(open_in_a_page(&file), None);
    }

    #[test]
    fn a_note_whose_server_is_gone_or_whose_time_is_up_holds_nothing() {
        let (dir, file, id) = Dir::new("stale");
        dir.note(&id, now() + LEASE);
        assert_eq!(open_in_a_page(&file), None, "nobody ever served it");
        std::fs::write(dir.0.join(META).join("serving"), "").unwrap();
        assert_eq!(open_in_a_page(&file), None, "nobody serves it now");

        // The next server clears what was left, and its own notes hold.
        let open = Open::new(&dir.0);
        assert!(!dir.0.join(META).join("open").join(&id).exists());
        dir.note(&id, now() + LEASE - 5);
        assert!(open_in_a_page(&file).is_some());
        // A second server does not clear a living one's.
        drop(Open::new(&dir.0));
        assert!(open_in_a_page(&file).is_some());

        dir.note(&id, now() - 1);
        assert_eq!(open_in_a_page(&file), None, "its time is up");
        dir.note(&id, now() + 100 * LEASE);
        assert_eq!(open_in_a_page(&file), None, "the clock was set back");
        std::fs::write(dir.0.join(META).join("open").join(&id), "{").unwrap();
        assert_eq!(open_in_a_page(&file), None, "half a note");

        dir.note(&id, now() + LEASE - 5);
        assert!(open_in_a_page(&file).is_some());
        drop(open);
        // A process another test is just starting has the lock until it runs its program.
        let let_go = (0..200).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            open_in_a_page(&file).is_none()
        });
        assert!(let_go, "the server is gone");
    }

    #[test]
    fn an_index_naming_a_path_for_an_id_reaches_no_file() {
        let (dir, file, _) = Dir::new("index");
        let _open = Open::new(&dir.0);
        let index = r#"{"docs": {"../../note": "trip/costs.fods"}}"#;
        std::fs::write(dir.0.join(META).join("index.json"), index).unwrap();
        std::fs::create_dir_all(dir.0.join(META).join("open")).unwrap();
        let note = Note {
            server: String::new(),
            process: 1,
            until: now() + LEASE - 5,
        };
        std::fs::write(dir.0.join("note"), serde_json::to_vec(&note).unwrap()).unwrap();
        assert_eq!(open_in_a_page(&file), None);
    }
}
