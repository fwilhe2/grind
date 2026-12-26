// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The store: a directory of ODF files and nothing else (`doc/server.md` §3, Tier 1), so every
//! other client opens the same files. Ids live in `.grind/index.json`, because a name is not a
//! key; a version tag is a hash of the bytes, so a file another program changed is simply a new
//! version.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use grind_core::DocumentKind;
use serde::{Deserialize, Serialize};

use crate::git::{Git, Version};
use crate::user::User;

/// The four extensions a document is listed under: the kind and the form are read off them.
const EXTENSIONS: [(&str, DocumentKind, bool); 4] = [
    ("fods", DocumentKind::Spreadsheet, false),
    ("ods", DocumentKind::Spreadsheet, true),
    ("fodt", DocumentKind::Text, false),
    ("odt", DocumentKind::Text, true),
];

pub(crate) const META: &str = ".grind";

pub(crate) struct Store {
    root: PathBuf,
    git: Option<Git>,
}

/// A document as the library lists it.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub(crate) struct Entry {
    pub id: String,
    /// The path below the store, `/`-separated.
    pub name: String,
    pub kind: &'static str,
    pub size: u64,
    /// Seconds since the epoch.
    pub modified: u64,
    pub etag: String,
}

/// A document to be read after the store is let go of.
pub(crate) struct Document {
    /// `None` for one read from a directory that is no store.
    pub id: Option<String>,
    pub name: String,
    path: PathBuf,
}

impl Document {
    /// A symbolic link put here since the library was listed is refused, as [`walk`] would have.
    pub(crate) fn read(&self) -> Result<Vec<u8>, String> {
        let meta = std::fs::symlink_metadata(&self.path).map_err(|e| e.to_string())?;
        if !meta.is_file() {
            return Err("not a file".to_owned());
        }
        std::fs::read(&self.path).map_err(|e| e.to_string())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    NotFound,
    /// Somebody saved first; this is the version on disk now.
    Stale(String),
    Exists(String),
    BadName(String),
    Unreadable(String),
    /// The store has no history: not a git work tree.
    NoHistory,
    Failed(String),
}

impl From<std::io::Error> for Refusal {
    fn from(error: std::io::Error) -> Self {
        Refusal::Failed(error.to_string())
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Index {
    docs: BTreeMap<String, String>,
}

impl Store {
    /// `root` must exist. Its `.grind/` is made, and ignored by git from inside.
    pub(crate) fn open(root: &Path) -> Result<Store, String> {
        let root = root
            .canonicalize()
            .map_err(|e| format!("{}: {e}", root.display()))?;
        if !root.is_dir() {
            return Err(format!("{} is not a directory", root.display()));
        }
        let meta = root.join(META);
        std::fs::create_dir_all(&meta).map_err(|e| format!("{}: {e}", meta.display()))?;
        let ignore = meta.join(".gitignore");
        if !ignore.exists() {
            std::fs::write(&ignore, "*\n").map_err(|e| format!("{}: {e}", ignore.display()))?;
        }
        let git = Git::find(&root).ok();
        Ok(Store { root, git })
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// Have a history even where `root` is in no git repository, by making it one.
    pub(crate) fn keep_history(&mut self) -> Result<(), String> {
        if self.git.is_none() {
            let git = Git::find_or_init(&self.root).map_err(|e| format!("no history: {e}"))?;
            self.git = Some(git);
        }
        Ok(())
    }

    pub(crate) fn has_history(&self) -> bool {
        self.git.is_some()
    }

    pub(crate) fn list(&self) -> Result<Vec<Entry>, Refusal> {
        let index = self.scan()?;
        let mut entries: Vec<Entry> = index
            .docs
            .iter()
            .filter_map(|(id, name)| self.entry(id, name).ok())
            .collect();
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(entries)
    }

    /// Every document, by name, with none of them read.
    pub(crate) fn documents(&self) -> Result<Vec<Document>, Refusal> {
        let mut documents: Vec<Document> = (self.scan()?.docs.into_iter())
            .map(|(id, name)| Document {
                path: self.root.join(&name),
                id: Some(id),
                name,
            })
            .collect();
        documents.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(documents)
    }

    pub(crate) fn get(&self, id: &str) -> Result<(Entry, Vec<u8>), Refusal> {
        let name = self.name_of(id)?;
        let bytes = std::fs::read(self.root.join(&name))?;
        Ok((self.entry(id, &name)?, bytes))
    }

    /// Replace a document, if `if_match` is still the version on disk (`*` is any). Here as in
    /// every write, `by` is the commit's author.
    pub(crate) fn put(
        &self,
        id: &str,
        if_match: &str,
        bytes: &[u8],
        by: Option<&User>,
    ) -> Result<Entry, Refusal> {
        let name = self.name_of(id)?;
        self.check_version(&name, Some(if_match))?;
        check_bytes(&name, bytes)?;
        self.keep_current(&name);
        grind_core::atomic::write(self.root.join(&name), bytes)?;
        self.commit(&[&name], &format!("Save {name}"), by);
        self.entry(id, &name)
    }

    /// A new document at `name`, in a folder made for it when there is none.
    pub(crate) fn create(
        &self,
        name: &str,
        bytes: &[u8],
        by: Option<&User>,
    ) -> Result<Entry, Refusal> {
        check_name(name)?;
        check_bytes(name, bytes)?;
        let path = self.free_place(name)?;
        grind_core::atomic::write(&path, bytes)?;
        let docs = self.scan()?.docs;
        let (id, _) = (docs.iter())
            .find(|(_, listed)| *listed == name)
            .ok_or(Refusal::NotFound)?;
        self.commit(&[name], &format!("Add {name}"), by);
        self.entry(id, name)
    }

    /// Rename or move to `new`, which is a path as the library lists one. The extension stays:
    /// the form is in the bytes.
    pub(crate) fn rename(
        &self,
        id: &str,
        if_match: Option<&str>,
        new: &str,
        by: Option<&User>,
    ) -> Result<Entry, Refusal> {
        check_name(new)?;
        let old = self.name_of(id)?;
        self.check_version(&old, if_match)?;
        if new == old {
            return self.entry(id, &old);
        }
        if extension(&old).map(|(e, ..)| e) != extension(new).map(|(e, ..)| e) {
            return Err(Refusal::BadName(format!(
                "{new} would change what kind of file {old} is"
            )));
        }
        let to = self.free_place(new)?;
        self.keep_current(&old);
        std::fs::rename(self.root.join(&old), &to)?;
        let mut index = self.scan_from(self.load_index())?;
        index.docs.insert(id.to_owned(), new.to_owned());
        index.docs.retain(|other, name| other == id || *name != new);
        self.save_index(&index)?;
        self.commit(&[&old, new], &format!("Rename {old} to {new}"), by);
        self.entry(id, new)
    }

    /// Move a document into `.grind/trash/`, which keeps it when there is no history to.
    pub(crate) fn delete(
        &self,
        id: &str,
        if_match: Option<&str>,
        by: Option<&User>,
    ) -> Result<(), Refusal> {
        let name = self.name_of(id)?;
        self.check_version(&name, if_match)?;
        let trash = self.root.join(META).join("trash");
        std::fs::create_dir_all(&trash)?;
        self.keep_current(&name);
        let file = name.rsplit('/').next().unwrap_or(&name);
        std::fs::rename(self.root.join(&name), trash.join(format!("{id}-{file}")))?;
        let mut index = self.load_index();
        index.docs.remove(id);
        self.save_index(&index)?;
        self.commit(&[&name], &format!("Delete {name}"), by);
        Ok(())
    }

    pub(crate) fn history(&self, id: &str) -> Result<Vec<Version>, Refusal> {
        let git = self.git.as_ref().ok_or(Refusal::NoHistory)?;
        let name = self.name_of(id)?;
        git.log(&name).map_err(Refusal::Failed)
    }

    /// The document's bytes at `rev`, one of its [`Store::history`]'s: nothing else reaches git.
    pub(crate) fn at(&self, id: &str, rev: &str) -> Result<Vec<u8>, Refusal> {
        let git = self.git.as_ref().ok_or(Refusal::NoHistory)?;
        let version = self
            .history(id)?
            .into_iter()
            .find(|v| v.rev == rev)
            .ok_or(Refusal::NotFound)?;
        git.show(&version.rev, &version.path)
            .map_err(Refusal::Failed)
    }

    /// Put the bytes of `rev` back as the current version — a save like any other.
    pub(crate) fn restore(
        &self,
        id: &str,
        if_match: &str,
        rev: &str,
        by: Option<&User>,
    ) -> Result<Entry, Refusal> {
        let bytes = self.at(id, rev)?;
        let name = self.name_of(id)?;
        self.check_version(&name, Some(if_match))?;
        check_bytes(&name, &bytes)?;
        self.keep_current(&name);
        grind_core::atomic::write(self.root.join(&name), &bytes)?;
        self.commit(&[&name], &format!("Restore {name} to {}", &rev[..7]), by);
        self.entry(id, &name)
    }

    /// The path of a document that is to be at `name`, its folders made. A folder that is a
    /// symbolic link is refused: the document would be outside the store, and never listed.
    fn free_place(&self, name: &str) -> Result<PathBuf, Refusal> {
        let path = self.root.join(name);
        if path.exists() {
            return Err(Refusal::Exists(name.to_owned()));
        }
        for (end, _) in name.match_indices('/') {
            let folder = &name[..end];
            let there = self.root.join(folder);
            match std::fs::symlink_metadata(&there) {
                Ok(meta) if meta.is_dir() => {}
                Ok(_) => return Err(Refusal::BadName(format!("{folder} is not a folder"))),
                Err(_) => std::fs::create_dir(&there)?,
            }
        }
        Ok(path)
    }

    // --- the index ---

    /// The directory is walked for it, which reaches a document through no symbolic link: a save
    /// writes through a link, so one swapped for a document must not be written as the place it
    /// points to.
    pub(crate) fn name_of(&self, id: &str) -> Result<String, Refusal> {
        self.scan()?.docs.remove(id).ok_or(Refusal::NotFound)
    }

    fn load_index(&self) -> Index {
        std::fs::read(self.index_path())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn save_index(&self, index: &Index) -> Result<(), Refusal> {
        let bytes = serde_json::to_vec_pretty(index).map_err(|e| Refusal::Failed(e.to_string()))?;
        grind_core::atomic::write(self.index_path(), &bytes).map_err(Refusal::from)
    }

    fn index_path(&self) -> PathBuf {
        self.root.join(META).join("index.json")
    }

    /// The index made to match the directory: an id for every new document, none for a gone one.
    fn scan(&self) -> Result<Index, Refusal> {
        self.scan_from(self.load_index())
    }

    fn scan_from(&self, mut index: Index) -> Result<Index, Refusal> {
        let mut found = BTreeSet::new();
        walk(&self.root, "", &mut found);
        let before = index.docs.len();
        // What is left in `found` is what no id names.
        index.docs.retain(|_, name| found.remove(name));
        let changed = index.docs.len() != before || !found.is_empty();
        for name in found {
            let id = fresh_id(&index);
            index.docs.insert(id, name);
        }
        if changed {
            self.save_index(&index)?;
        }
        Ok(index)
    }

    fn entry(&self, id: &str, name: &str) -> Result<Entry, Refusal> {
        let path = self.root.join(name);
        let meta = std::fs::metadata(&path).map_err(|_| Refusal::NotFound)?;
        let bytes = std::fs::read(&path)?;
        let kind = extension(name).ok_or(Refusal::NotFound)?.1;
        Ok(Entry {
            id: id.to_owned(),
            name: name.to_owned(),
            kind: kind_key(kind),
            size: meta.len(),
            modified: meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs()),
            etag: etag(&bytes),
        })
    }

    fn check_version(&self, name: &str, if_match: Option<&str>) -> Result<(), Refusal> {
        let Some(wanted) = if_match else {
            return Ok(());
        };
        let now = etag(&std::fs::read(self.root.join(name))?);
        if wanted == "*" || unquote(wanted) == unquote(&now) {
            Ok(())
        } else {
            Err(Refusal::Stale(now))
        }
    }

    /// Commit what is about to be written over or moved, when another program wrote it and
    /// nobody committed it: the version a save replaces is always in the history. No user is its
    /// author, since whoever replaces it did not write it.
    fn keep_current(&self, name: &str) {
        self.commit(&[name], &format!("{name} as it was found"), None);
    }

    fn commit(&self, paths: &[&str], message: &str, by: Option<&User>) {
        if let Some(git) = &self.git
            && let Err(error) = git.commit(paths, message, by.map(User::author).as_deref())
        {
            // The file is written either way; a history that missed one save is not a reason to
            // refuse it.
            eprintln!("grind serve: {error}");
        }
    }
}

fn kind_key(kind: DocumentKind) -> &'static str {
    match kind {
        DocumentKind::Spreadsheet => "spreadsheet",
        DocumentKind::Text => "text",
        DocumentKind::Presentation => "presentation",
    }
}

/// The id the store at `root` last listed the document `name` under.
pub(crate) fn id_in(root: &Path, name: &str) -> Option<String> {
    let bytes = std::fs::read(root.join(META).join("index.json")).ok()?;
    let index: Index = serde_json::from_slice(&bytes).ok()?;
    let mut docs = index.docs.into_iter();
    docs.find_map(|(id, listed)| (listed == name && is_id(&id)).then_some(id))
}

/// The documents a library of `dir` would list, by name, with no store made of it.
pub(crate) fn below(dir: &Path) -> std::io::Result<Vec<Document>> {
    // The walk passes over a folder it may not read, which here would be an empty answer.
    std::fs::read_dir(dir)?;
    let mut names = BTreeSet::new();
    walk(dir, "", &mut names);
    Ok(names
        .into_iter()
        .map(|name| Document {
            id: None,
            path: dir.join(&name),
            name,
        })
        .collect())
}

/// The documents below `dir`, by extension. Dot entries and symbolic links are not followed, so
/// nothing written here lands outside the store.
fn walk(dir: &Path, prefix: &str, out: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if name.starts_with('.') || kind.is_symlink() {
            continue;
        }
        let relative = format!("{prefix}{name}");
        if kind.is_dir() {
            walk(&entry.path(), &format!("{relative}/"), out);
        } else if kind.is_file() && extension(&name).is_some() {
            out.insert(relative);
        }
    }
}

fn extension(name: &str) -> Option<(&'static str, DocumentKind, bool)> {
    let (_, ext) = name.rsplit_once('.')?;
    EXTENSIONS
        .into_iter()
        .find(|(e, ..)| e.eq_ignore_ascii_case(ext))
}

/// A path below the store that a document may be created at or moved to.
fn check_name(name: &str) -> Result<(), Refusal> {
    let bad = |why: &str| Err(Refusal::BadName(format!("{name}: {why}")));
    if name
        .split('/')
        .any(|part| part.is_empty() || part.starts_with('.'))
    {
        return bad("a name, and each folder in it, may not be empty or start with a dot");
    }
    if name.contains('\\') || name.chars().any(char::is_control) {
        return bad("a name may not contain a backslash or a control character");
    }
    if extension(name).is_none() {
        return bad("a document is .fods, .ods, .fodt or .odt");
    }
    Ok(())
}

/// The bytes are a document of the kind and form the name says, and the core reads them.
fn check_bytes(name: &str, bytes: &[u8]) -> Result<(), Refusal> {
    let (_, kind, package) = extension(name).ok_or(Refusal::NotFound)?;
    let unreadable = |why: String| Err(Refusal::Unreadable(format!("{name}: {why}")));
    if bytes.starts_with(b"PK") != package {
        return unreadable(if package {
            "not a package, which the name says it is".to_owned()
        } else {
            "not a flat document, which the name says it is".to_owned()
        });
    }
    if grind_core::kind::kind(bytes) != Some(kind) {
        return unreadable(format!("not a {}", kind.label()));
    }
    let read = match kind {
        DocumentKind::Spreadsheet => grind_sheet::read_bytes(name, bytes)
            .map(drop)
            .map_err(|e| e.to_string()),
        _ => grind_text::read_bytes(name, bytes)
            .map(drop)
            .map_err(|e| e.to_string()),
    };
    read.or_else(unreadable)
}

/// FNV-1a over the bytes, quoted as HTTP wants a tag: the same file is the same tag across
/// restarts and builds.
#[must_use]
pub fn etag(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("\"{hash:016x}\"")
}

fn unquote(tag: &str) -> &str {
    tag.trim().trim_start_matches("W/").trim_matches('"')
}

/// Whether `text` is written as an id is.
pub(crate) fn is_id(text: &str) -> bool {
    text.len() == 12 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Twelve hex digits from the standard library's per-process random keys.
fn fresh_id(index: &Index) -> String {
    loop {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_usize(index.docs.len());
        let id = format!("{:012x}", hasher.finish() >> 16);
        if !index.docs.contains_key(&id) {
            return id;
        }
    }
}
