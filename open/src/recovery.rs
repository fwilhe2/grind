// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Recovery copies: a document with unsaved edits is written, a moment after each, to a folder of
//! grind's own, and offered at the next start when the process ended without saving or discarding
//! it (`doc/recovery.md`). The document's own file is never touched, and nothing here is ever an
//! error somebody sees.
//!
//! A copy is `<id>.copy` — a line for what it is, one for the document's kind, one for its name, one for its path,
//! then its bytes — beside `<id>.lock`, locked by the process that writes it for as long as that
//! lives. The system lets go of a lock with its process, so a copy nobody holds is left behind.

use grind_core::{tr, tr_n};
use std::fs::{self, File, TryLockError};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use grind_core::DocumentKind;

use crate::{Document, Unopened, beside};

const FIRST_LINE: &str = "grind recovery copy 1";

/// What a Markdown document has in the place of its kind: its bytes do not say it.
const MARKDOWN: &str = "markdown";

/// How long after an edit a copy is made, and how many times longer than the last one took, so a
/// document that is slow to write is not written all the time.
const PAUSE: Duration = Duration::from_millis(1500);
const SHARE: u32 = 20;
const LONGEST: Duration = Duration::from_mins(1);

/// How long to wait, by how long the last copy took.
type Pause = fn(Duration) -> Duration;

/// How long to wait after the next edit when the last copy took this long to write.
#[must_use]
pub fn recovery_pause(took: Duration) -> Duration {
    (took * SHARE).clamp(PAUSE, LONGEST)
}

/// How long ago `minutes` was, as a person says it.
#[must_use]
pub fn ago(minutes: u64) -> String {
    let some = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    match minutes {
        0 => tr!("just now").to_owned(),
        1..60 => tr_n!("{count} minute ago", "{count} minutes ago", some(minutes)),
        60..1440 => tr_n!("{count} hour ago", "{count} hours ago", some(minutes / 60)),
        _ => tr_n!("{count} day ago", "{count} days ago", some(minutes / 1440)),
    }
}

/// How old what no copy belongs to has to be before it is cleared away.
const STALE: Duration = Duration::from_hours(24);

/// The name of the thread a copy is written on.
pub const RECOVERY_WORKER: &str = "recovery";

/// The document as bytes, made on the worker from what [`Copier`] took.
type Writer = Box<dyn FnOnce() -> Option<Vec<u8>> + Send>;
/// Takes the document as it is now, holding it no longer than that takes. `None` when there is no
/// whole document to take any more, which ends the copying.
pub type Copier = Box<dyn Fn() -> Option<Writer> + Send>;

/// Takes the document `app` has open.
pub fn copy_sheet(app: Arc<grind_sheet::App>) -> Copier {
    Box::new(move || {
        let write = app.copy_to_write()?;
        Some(Box::new(move || write().ok()))
    })
}

/// [`copy_sheet`], for a text document.
pub fn copy_text(app: Arc<grind_text::App>) -> Copier {
    Box::new(move || {
        let write = app.copy_to_write()?;
        Some(Box::new(move || write().ok()))
    })
}

/// Where this person's copies are.
#[must_use]
pub fn recovery_folder() -> Option<PathBuf> {
    grind_core::state_file(|name| std::env::var_os(name), "recovery")
}

/// A copy's files, and the lock that says whose they are.
struct Held {
    folder: PathBuf,
    id: String,
    _lock: File,
}

impl Held {
    fn new(folder: &Path) -> io::Result<Held> {
        make_private(folder)?;
        let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let id = format!(
            "{:x}-{:x}",
            std::process::id(),
            since.unwrap_or_default().as_nanos()
        );
        let lock = private().create_new(true).open(file(folder, &id, "lock"))?;
        // A file system without locks offers the copy while it is still being written, which is
        // better than never.
        let _ = lock.try_lock();
        Ok(Held {
            folder: folder.to_path_buf(),
            id,
            _lock: lock,
        })
    }

    fn file(&self, kind: &str) -> PathBuf {
        file(&self.folder, &self.id, kind)
    }

    /// Write a copy beside the one there is, which [`Held::replace`] then puts in its place.
    fn write(&self, about: &About, bytes: &[u8]) -> io::Result<()> {
        // A path that is no line of text is left out: the document is then an untitled one.
        let path = about.path.as_deref().and_then(Path::to_str);
        let path = path.filter(|path| !path.contains('\n')).unwrap_or_default();
        let mut out = private()
            .create(true)
            .truncate(true)
            .open(self.file("new"))?;
        let name = about.name.replace('\n', " ");
        let kind = grind_core::kind(bytes).and_then(DocumentKind::command);
        let kind = kind.unwrap_or(MARKDOWN);
        write!(out, "{FIRST_LINE}\n{kind}\n{name}\n{path}\n")?;
        out.write_all(bytes)?;
        out.sync_all()
    }

    fn replace(&self) -> io::Result<()> {
        fs::rename(self.file("new"), self.file("copy"))
    }
}

fn file(folder: &Path, id: &str, kind: &str) -> PathBuf {
    folder.join(format!("{id}.{kind}"))
}

/// Options for a file only its owner reads.
fn private() -> fs::OpenOptions {
    let mut options = File::options();
    options.write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

fn make_private(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}

/// What a copy is a copy of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct About {
    name: String,
    /// Where the document was saved to, when it was anywhere.
    path: Option<PathBuf>,
    markdown: bool,
}

/// A copy whose process is gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Left {
    pub kind: DocumentKind,
    about: About,
    at: SystemTime,
    copy: PathBuf,
}

/// The copies in `folder` no process is writing, the newest first.
#[must_use]
pub fn left_behind(folder: &Path) -> Vec<Left> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.extension().is_some_and(|kind| kind == "copy") {
            if !is_held(&path) {
                found.extend(Left::read(path));
            }
        } else if !path.with_extension("copy").exists() && is_stale(&path) && !is_held(&path) {
            let _ = fs::remove_file(path);
        }
    }
    found.sort_by_key(|left| std::cmp::Reverse(left.at));
    found
}

fn is_held(copy: &Path) -> bool {
    File::open(copy.with_extension("lock"))
        .is_ok_and(|lock| matches!(lock.try_lock(), Err(TryLockError::WouldBlock)))
}

fn is_stale(path: &Path) -> bool {
    let changed = fs::metadata(path).and_then(|meta| meta.modified()).ok();
    changed.is_some_and(|at| at.elapsed().is_ok_and(|age| age > STALE))
}

impl Left {
    fn read(copy: PathBuf) -> Option<Left> {
        let opened = File::open(&copy).ok()?;
        let at = opened.metadata().ok()?.modified().ok()?;
        let (kind, about) = heading(&mut BufReader::new(opened)).ok()?;
        Some(Left {
            kind,
            about,
            at,
            copy,
        })
    }

    /// What the document was called.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.about.name
    }

    /// What to call the document once it is recovered: over a file written since, a name of its own,
    /// or saving would offer that file's.
    #[must_use]
    pub fn title(&self) -> String {
        if self.is_overtaken() {
            format!("Recovered {}", self.name())
        } else {
            self.name().to_owned()
        }
    }

    /// Whether it is of the document at `path`.
    #[must_use]
    pub fn is_of(&self, path: &Path) -> bool {
        self.about.path.is_some() && self.about.path == std::path::absolute(path).ok()
    }

    /// Where saving goes on writing: nowhere for a document no file held, or whose file was
    /// written since the copy was, which saving would undo.
    #[must_use]
    pub fn saves_to(&self) -> Option<&Path> {
        let path = self.about.path.as_deref()?;
        let written = fs::metadata(path).and_then(|meta| meta.modified()).ok();
        written.is_none_or(|at| at <= self.at).then_some(path)
    }

    /// Whether the document's file was written since the copy was, for a word about it.
    #[must_use]
    pub fn is_overtaken(&self) -> bool {
        self.about.path.is_some() && self.saves_to().is_none()
    }

    /// What a window says once it shows it.
    #[must_use]
    pub fn said(&self) -> &'static str {
        if self.is_overtaken() {
            tr!("Recovered. The file was changed since, so Save asks for a new name")
        } else {
            tr!("Recovered. Save to keep it")
        }
    }

    /// How long ago it was written, as a person says it.
    #[must_use]
    pub fn ago(&self, now: SystemTime) -> String {
        ago(now.duration_since(self.at).unwrap_or_default().as_secs() / 60)
    }

    /// The document, and the copy itself, which stays until what is opened from it is saved or
    /// discarded. Slow for a large one, and touches no window.
    ///
    /// # Errors
    /// When another window took it meanwhile, or it cannot be read.
    pub fn open(&self) -> Result<(Document, Taken), Unopened> {
        let failed = |error: &dyn std::fmt::Display| Unopened::Failed(error.to_string());
        let (bytes, taken) = self.take().map_err(|error| failed(&error))?;
        let document = match self.kind {
            DocumentKind::Spreadsheet => Document::Sheet(Box::new(
                grind_sheet::read_bytes(self.name(), &bytes).map_err(|error| failed(&error))?,
            )),
            DocumentKind::Text => {
                let app = grind_text::App::new();
                if self.about.markdown {
                    // Its pictures are beside the document, not the copy.
                    let resolve = beside(self.about.path.as_deref().unwrap_or(Path::new("")));
                    app.open_markdown("copy.md", &bytes, &resolve)
                } else {
                    app.open_bytes(self.name(), &bytes)
                }
                .map_err(|error| failed(&error))?;
                Document::Text(Box::new(app))
            }
            DocumentKind::Presentation => return Err(Unopened::Other(self.kind)),
        };
        Ok((document, taken))
    }

    fn take(&self) -> io::Result<(Vec<u8>, Taken)> {
        let lock = private()
            .create(true)
            .truncate(false)
            .open(self.copy.with_extension("lock"))?;
        if matches!(lock.try_lock(), Err(TryLockError::WouldBlock)) {
            return Err(io::Error::other(tr!("another window has it open")));
        }
        let mut copy = BufReader::new(File::open(&self.copy)?);
        heading(&mut copy)?;
        let mut bytes = Vec::new();
        copy.read_to_end(&mut bytes)?;
        let part = |part: Option<&std::ffi::OsStr>| part.unwrap_or_default().to_os_string();
        let held = Held {
            folder: self.copy.parent().unwrap_or(Path::new("")).to_path_buf(),
            id: part(self.copy.file_stem()).to_string_lossy().into_owned(),
            _lock: lock,
        };
        Ok((bytes, Taken(held)))
    }

    /// Delete it. The work in it is nowhere else.
    pub fn discard(&self) {
        for kind in ["copy", "new", "lock"] {
            let _ = fs::remove_file(self.copy.with_extension(kind));
        }
    }
}

/// A copy that is being gone on with, for [`Keeper::resume`].
pub struct Taken(Held);

/// The lines a copy starts with.
fn heading(copy: &mut impl BufRead) -> io::Result<(DocumentKind, About)> {
    let mut line = || -> io::Result<String> {
        let mut line = String::new();
        copy.read_line(&mut line)?;
        Ok(line.trim_end_matches('\n').to_owned())
    };
    if line()? != FIRST_LINE {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let said = line()?;
    let kind = match said.as_str() {
        "sheet" => DocumentKind::Spreadsheet,
        "text" | MARKDOWN => DocumentKind::Text,
        _ => return Err(io::ErrorKind::InvalidData.into()),
    };
    let (name, path) = (line()?, line()?);
    let path = (!path.is_empty()).then(|| PathBuf::from(path));
    let about = About {
        name,
        path,
        markdown: said == MARKDOWN,
    };
    Ok((kind, about))
}

/// Keeps the recovery copy of one open document. Dropping it leaves the copy where it is, as a
/// crash would: [`Keeper::let_go`] says that the work is saved or not wanted.
pub struct Keeper {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    about: About,
    /// Counts the edits, and how many of them the copy holds or nobody wants.
    edits: u64,
    kept: u64,
    /// Counts what was let go of: a copy begun before is then not wanted.
    let_go: u64,
    held: Option<Arc<Held>>,
    closing: bool,
}

impl State {
    fn is_waiting(&self) -> bool {
        self.edits != self.kept
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Keeper {
    /// Watch over a document just opened, which `copier` takes.
    #[must_use]
    pub fn new(folder: PathBuf, copier: Copier) -> Keeper {
        Keeper::start(folder, None, copier, recovery_pause)
    }

    /// Watch over a document opened from a copy left behind.
    #[must_use]
    pub fn resume(taken: Taken, copier: Copier) -> Keeper {
        Keeper::start(
            taken.0.folder.clone(),
            Some(taken.0),
            copier,
            recovery_pause,
        )
    }

    fn start(folder: PathBuf, held: Option<Held>, copier: Copier, pause: Pause) -> Keeper {
        let shared = Arc::new(Shared::default());
        shared.state().held = held.map(Arc::new);
        let given = shared.clone();
        let worker = std::thread::Builder::new()
            .name(RECOVERY_WORKER.to_owned())
            // The writers recurse into nested elements, as the readers do.
            .stack_size(8 << 20)
            .spawn(move || keep(&given, &folder, &copier, pause))
            .ok();
        Keeper { shared, worker }
    }

    /// What the document is called, and where it was saved, for whoever is offered the copy.
    pub fn belongs(&self, name: &str, path: Option<&Path>) {
        self.shared.state().about = About {
            name: name.to_owned(),
            path: path.and_then(|path| std::path::absolute(path).ok()),
            markdown: false,
        };
    }

    /// The document was edited. Costs nothing: call it for every edit.
    pub fn edited(&self) {
        self.shared.state().edits += 1;
        self.shared.changed.notify_all();
    }

    /// The document was saved, or is given up: there is nothing to recover until it is edited
    /// again.
    pub fn let_go(&self) {
        let mut state = self.shared.state();
        state.kept = state.edits;
        state.let_go += 1;
        if let Some(held) = &state.held {
            let _ = fs::remove_file(held.file("copy"));
        }
        drop(state);
        self.shared.changed.notify_all();
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.shared.state().closing = true;
        self.shared.changed.notify_all();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        if let Some(held) = self.shared.state().held.take()
            && !held.file("copy").exists()
        {
            for kind in ["new", "lock"] {
                let _ = fs::remove_file(held.file(kind));
            }
        }
    }
}

/// The worker: a copy once the edits have had a moment to settle, and one more at the end for
/// those that have not.
fn keep(shared: &Shared, folder: &Path, copier: &Copier, pause: Pause) {
    let recover = PoisonError::into_inner;
    let mut wait = pause(Duration::ZERO);
    loop {
        let state = shared.state();
        let state = shared
            .changed
            .wait_while(state, |s| !s.closing && !s.is_waiting())
            .unwrap_or_else(recover);
        let (state, _) = shared
            .changed
            .wait_timeout_while(state, wait, |s| !s.closing && s.is_waiting())
            .unwrap_or_else(PoisonError::into_inner);
        if !state.is_waiting() {
            if state.closing {
                return;
            }
            continue;
        }
        let (edits, let_go, closing) = (state.edits, state.let_go, state.closing);
        let (about, held) = (state.about.clone(), state.held.clone());
        drop(state);

        let began = Instant::now();
        let Some(writer) = copier() else {
            return;
        };
        let written = writer().and_then(|bytes| {
            let held = held.map_or_else(|| Held::new(folder).map(Arc::new), Ok);
            let held = held.ok()?;
            held.write(&about, &bytes).ok()?;
            Some(held)
        });
        let mut state = shared.state();
        // One that could not be written is tried again after the next edit.
        state.kept = state.kept.max(edits);
        if let Some(held) = written {
            if state.let_go == let_go {
                let _ = held.replace();
            } else {
                let _ = fs::remove_file(held.file("new"));
            }
            state.held = Some(held);
        }
        if closing {
            return;
        }
        drop(state);
        wait = pause(began.elapsed());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A folder of its own, and a document whose text is the number of times it was taken.
    fn place(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("grind-recovery-{name}"));
        let _ = fs::remove_dir_all(&folder);
        folder
    }

    const FLAT: &str = r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" office:mimetype="application/vnd.oasis.opendocument.text"/>"#;

    fn counting() -> (Arc<AtomicU32>, Copier) {
        let taken = Arc::new(AtomicU32::new(0));
        let counted = taken.clone();
        let copier = move || {
            let text = format!("{FLAT}{}", counted.fetch_add(1, Ordering::SeqCst) + 1);
            Some(Box::new(move || Some(text.into_bytes())) as Writer)
        };
        (taken, Box::new(copier))
    }

    fn quick(folder: &Path, copier: Copier) -> Keeper {
        Keeper::start(folder.into(), None, copier, |_| Duration::from_millis(20))
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        let began = Instant::now();
        while !done() {
            assert!(began.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn copies(folder: &Path) -> usize {
        let files = fs::read_dir(folder).into_iter().flatten().flatten();
        files
            .filter(|file| file.path().extension().is_some_and(|kind| kind == "copy"))
            .count()
    }

    #[test]
    fn an_edit_is_kept_and_offered_once_its_process_is_gone() {
        let folder = place("offered");
        let keeper = quick(&folder, counting().1);
        keeper.belongs("Plan\n2026.fods", Some(Path::new("/home/me/Plan.fods")));
        assert_eq!(copies(&folder), 0, "nothing was edited");
        keeper.edited();
        until("a copy", || copies(&folder) == 1);
        assert_eq!(left_behind(&folder), [], "its process still writes it");

        drop(keeper);
        let left = left_behind(&folder);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].name(), "Plan 2026.fods");
        assert_eq!(left[0].kind, DocumentKind::Text);
        assert!(left[0].is_of(Path::new("/home/me/Plan.fods")));
        assert_eq!(left[0].saves_to(), Some(Path::new("/home/me/Plan.fods")));
        let (bytes, taken) = left[0].take().unwrap();
        assert_eq!(bytes, format!("{FLAT}1").as_bytes());
        assert!(left[0].take().is_err(), "only one window goes on with it");
        assert_eq!(left_behind(&folder), []);

        // Gone on with, it stays until the work is saved.
        let keeper = Keeper::resume(taken, counting().1);
        assert_eq!(copies(&folder), 1);
        keeper.let_go();
        drop(keeper);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    }

    #[test]
    fn what_is_saved_or_given_up_leaves_nothing() {
        let folder = place("let-go");
        let keeper = quick(&folder, counting().1);
        keeper.edited();
        until("a copy", || copies(&folder) == 1);
        keeper.let_go();
        assert_eq!(copies(&folder), 0);
        keeper.edited();
        until("another copy", || copies(&folder) == 1);
        keeper.edited();
        keeper.let_go();
        drop(keeper);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    }

    /// Saving while a copy is being written: it is finished late, and not wanted.
    #[test]
    fn a_copy_begun_before_a_save_does_not_outlive_it() {
        let folder = place("late");
        let (begun, go) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
        let (saw, may) = (begun.clone(), go.clone());
        let keeper = quick(
            &folder,
            Box::new(move || {
                let (saw, may) = (saw.clone(), may.clone());
                Some(Box::new(move || {
                    saw.store(1, Ordering::SeqCst);
                    until("leave to go on", || may.load(Ordering::SeqCst) == 1);
                    Some(FLAT.into())
                }))
            }),
        );
        keeper.edited();
        until("a copy begun", || begun.load(Ordering::SeqCst) == 1);
        keeper.let_go();
        go.store(1, Ordering::SeqCst);
        drop(keeper);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    }

    /// The last edits have had no time to settle when the terminal goes away or a window's code
    /// panics.
    #[test]
    fn the_last_edits_are_kept_on_the_way_out() {
        let folder = place("last");
        let slow = |_| Duration::from_mins(5);
        let keeper = Keeper::start(folder.clone(), None, counting().1, slow);
        keeper.edited();
        let began = Instant::now();
        drop(keeper);
        assert!(began.elapsed() < Duration::from_mins(1), "nobody waits");
        assert_eq!(left_behind(&folder).len(), 1);
    }

    /// An edit that left the document half made ends the copying, and the copy from before stays.
    #[test]
    fn a_document_that_cannot_be_taken_keeps_the_copy_from_before() {
        let folder = place("half");
        let taken = AtomicU32::new(0);
        let once = move || {
            (taken.fetch_add(1, Ordering::SeqCst) == 0)
                .then(|| Box::new(|| Some(FLAT.into())) as Writer)
        };
        let keeper = quick(&folder, Box::new(once));
        keeper.edited();
        until("a copy", || copies(&folder) == 1);
        keeper.edited();
        drop(keeper);
        assert_eq!(left_behind(&folder)[0].take().unwrap().0, FLAT.as_bytes());
    }

    #[test]
    fn many_edits_are_few_copies_and_the_last_is_in_one() {
        let folder = place("few");
        let (taken, copier) = counting();
        let keeper = Keeper::start(folder.clone(), None, copier, |_| Duration::from_millis(200));
        let began = Instant::now();
        for _ in 0..500 {
            keeper.edited();
        }
        until("a copy", || copies(&folder) == 1);
        assert!(began.elapsed() >= Duration::from_millis(200));
        drop(keeper);
        assert!(taken.load(Ordering::SeqCst) <= 2);
        left_behind(&folder)[0].discard();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    }

    /// What was typed into either kind of document comes back, over the file it was read from or
    /// not where that has been written since.
    #[test]
    fn both_kinds_open_as_they_were() {
        let folder = place("kinds");
        let file = std::env::temp_dir().join("grind-recovery-kinds.fods");
        fs::write(&file, "older").unwrap();
        let sheets = Arc::new(grind_sheet::App::new());
        sheets
            .set_cell(0, grind_sheet::Pos::new(2, 1), 42.0)
            .unwrap();
        let texts = Arc::new(grind_text::App::new());
        texts.set_text(0, "kept").unwrap();
        for (copier, path) in [(copy_sheet(sheets), Some(&*file)), (copy_text(texts), None)] {
            let keeper = quick(&folder, copier);
            keeper.belongs("it", path);
            keeper.edited();
        }
        let all = left_behind(&folder);
        assert_eq!(all.len(), 2);
        for left in all {
            match left.open().unwrap_or_else(|why| panic!("{why}")).0 {
                Document::Sheet(document) => {
                    let app = grind_sheet::App::new();
                    app.open_document(*document).unwrap();
                    let here = grind_sheet::Pos::new(2, 1);
                    assert_eq!(app.input_text(0, here).unwrap(), "42");
                    assert_eq!(left.saves_to(), Some(&*file));
                    let later = left.at + Duration::from_mins(1);
                    let written = File::options().write(true).open(&file).unwrap();
                    written.set_modified(later).unwrap();
                    assert!(left.is_overtaken());
                }
                Document::Text(app) => {
                    assert_eq!(app.input_text(0).unwrap(), "kept");
                    assert!(left.saves_to().is_none() && !left.is_overtaken());
                }
            }
        }
        fs::remove_file(file).unwrap();
    }

    /// A Markdown document comes back as one: what was not edited keeps its own spelling.
    #[test]
    fn a_markdown_document_is_still_markdown() {
        let folder = place("markdown");
        let app = Arc::new(grind_text::App::new());
        let source = "Title\n=====\n\n* one\n* two\n\nlast\n";
        app.open_markdown("notes.md", source.as_bytes(), &crate::nowhere)
            .unwrap();
        app.set_text(3, "edited").unwrap();
        let keeper = quick(&folder, copy_text(app));
        // A name that does not say it is Markdown: the copy has to.
        keeper.belongs("Untitled", None);
        keeper.edited();
        drop(keeper);
        let left = left_behind(&folder).remove(0);
        assert_eq!(left.kind, DocumentKind::Text);
        let Document::Text(app) = left.open().unwrap_or_else(|why| panic!("{why}")).0 else {
            panic!("it is a text document");
        };
        assert!(app.is_markdown());
        let pictures = grind_text::commonmark::Pictures::beside("notes.md");
        let written = app.save_markdown(&pictures).unwrap().markdown;
        assert_eq!(written, source.replace("last", "edited"));
    }

    #[test]
    fn a_file_that_is_no_copy_is_not_offered() {
        let folder = place("nonsense");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("1.copy"), "something else\n").unwrap();
        fs::write(folder.join("2.new"), "just begun").unwrap();
        assert_eq!(left_behind(&folder), []);
        assert!(folder.join("2.new").exists(), "somebody may be writing it");
    }

    /// What a process that died left without a copy goes after a day, unless somebody holds it; a
    /// copy stays however old it is.
    #[test]
    fn only_old_leftovers_are_cleared_away() {
        let folder = place("leftovers");
        fs::create_dir_all(&folder).unwrap();
        let aged = |name: &str, says: &str, hours: u64| {
            let path = folder.join(name);
            fs::write(&path, says).unwrap();
            let file = File::options().write(true).open(&path).unwrap();
            let then = SystemTime::now() - Duration::from_hours(hours);
            file.set_modified(then).unwrap();
            path
        };
        let gone = [aged("1.lock", "", 25), aged("1.new", "", 25)];
        let held = aged("2.lock", "", 25);
        let lock = File::open(&held).unwrap();
        lock.try_lock().unwrap();
        let copy = format!("{FIRST_LINE}\ntext\nOld\n\n{FLAT}");
        let kept = [
            held,
            aged("3.lock", "", 23),
            aged("4.lock", "", 25),
            aged("4.copy", &copy, 24 * 365),
        ];
        let left = left_behind(&folder);
        assert_eq!(left.iter().map(Left::name).collect::<Vec<_>>(), ["Old"]);
        for path in gone {
            assert!(!path.exists(), "{}", path.display());
        }
        for path in kept {
            assert!(path.exists(), "{}", path.display());
        }
    }

    #[test]
    fn a_copy_says_whose_it_is_and_how_old() {
        let file = std::env::temp_dir().join("grind-recovery-whose.fods");
        fs::write(&file, "as it was").unwrap();
        let now = SystemTime::now();
        let left = |path: Option<&Path>, at| Left {
            kind: DocumentKind::Spreadsheet,
            about: About {
                name: "Plan.fods".to_owned(),
                path: path.map(Path::to_path_buf),
                markdown: false,
            },
            at,
            copy: PathBuf::new(),
        };
        let later = left(Some(&file), now + Duration::from_mins(1));
        assert!(later.is_of(&file));
        assert!(!later.is_of(&file.with_extension("ods")));
        assert_eq!(later.title(), "Plan.fods");
        let earlier = left(Some(&file), now - Duration::from_mins(125));
        assert_eq!(earlier.title(), "Recovered Plan.fods");
        assert_eq!(earlier.ago(now), "2 hours ago");
        assert_eq!(later.ago(now), "just now", "a clock that was set back");
        let untitled = left(None, now);
        assert!(!untitled.is_of(&file) && !untitled.is_of(Path::new("")));
        assert_eq!(untitled.title(), "Plan.fods");
        fs::remove_file(file).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn only_its_owner_reads_a_copy() {
        use std::os::unix::fs::PermissionsExt;
        let folder = place("private");
        let keeper = quick(&folder, counting().1);
        keeper.edited();
        drop(keeper);
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&folder), 0o700);
        for file in fs::read_dir(&folder).unwrap() {
            assert_eq!(mode(&file.unwrap().path()), 0o600);
        }
    }

    #[test]
    fn how_long_ago_is_said_in_one_unit() {
        assert_eq!(ago(0), "just now");
        assert_eq!(ago(1), "1 minute ago");
        assert_eq!(ago(150), "2 hours ago");
        assert_eq!(ago(3000), "2 days ago");
    }

    #[test]
    fn a_document_slow_to_write_is_written_less_often() {
        assert_eq!(recovery_pause(Duration::from_millis(2)), PAUSE);
        assert_eq!(
            recovery_pause(Duration::from_secs(1)),
            Duration::from_secs(20)
        );
        assert_eq!(recovery_pause(Duration::from_secs(9)), LONGEST);
    }
}
