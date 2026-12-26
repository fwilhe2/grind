// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a window remembers of each document it showed: its size, whether the Details pane was
//! open, and the zoom. Kept in one small file where the platform keeps such state, one line a
//! document, the most recent first; never in the document.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

/// How many documents are remembered; the oldest falls off.
const KEPT: usize = 200;

/// A window as it was last closed on one document.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Remembered {
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
    pub details: bool,
    pub zoom: f64,
}

/// What a window last showed `document` as, if it was ever closed on it.
#[must_use]
pub fn recall_window(document: &Path) -> Option<Remembered> {
    recall_at(&store(|name| std::env::var_os(name))?, document)
}

/// Remember how a window showed `document`, for the next window that opens it.
///
/// # Errors
/// When there is nowhere to keep it, or it cannot be written.
pub fn remember_window(document: &Path, seen: Remembered) -> io::Result<()> {
    let path = store(|name| std::env::var_os(name))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no state directory"))?;
    remember_at(&path, document, seen)
}

fn recall_at(store: &Path, document: &Path) -> Option<Remembered> {
    find(&std::fs::read_to_string(store).ok()?, &key(document))
}

fn remember_at(store: &Path, document: &Path, seen: Remembered) -> io::Result<()> {
    let old = std::fs::read_to_string(store).unwrap_or_default();
    if let Some(dir) = store.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::atomic::write(store, updated(&old, &key(document), seen))
}

/// The file it is kept in.
fn store(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    state_file(var, "windows")
}

/// A file of remembered state named `name`: in the XDG state directory, Application Support on a
/// Mac, the local application data on Windows.
#[must_use]
pub fn state_file(var: impl Fn(&str) -> Option<OsString>, name: &str) -> Option<PathBuf> {
    let set = |name: &str| var(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let dir = if cfg!(target_os = "macos") {
        set("HOME").map(|home| home.join("Library/Application Support"))
    } else if cfg!(windows) {
        set("LOCALAPPDATA").or_else(|| set("APPDATA"))
    } else {
        set("XDG_STATE_HOME").or_else(|| set("HOME").map(|home| home.join(".local/state")))
    }?;
    Some(dir.join("grind").join(name))
}

fn key(document: &Path) -> String {
    std::fs::canonicalize(document)
        .unwrap_or_else(|_| document.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

/// A line: width, height, maximized, details, zoom, then the path, which may hold a tab.
fn line(path: &str, seen: Remembered) -> String {
    let flag = |on: bool| if on { "1" } else { "0" };
    format!(
        "{}\t{}\t{}\t{}\t{}\t{path}\n",
        seen.width,
        seen.height,
        flag(seen.maximized),
        flag(seen.details),
        seen.zoom
    )
}

fn parse(line: &str) -> Option<(&str, Remembered)> {
    let mut fields = line.splitn(6, '\t');
    let mut next = || fields.next();
    let width = next()?.parse().ok()?;
    let height = next()?.parse().ok()?;
    let maximized = next()? == "1";
    let details = next()? == "1";
    let zoom: f64 = next()?.parse().ok()?;
    let path = next()?;
    (width > 0 && height > 0 && zoom.is_finite() && zoom > 0.0).then_some((
        path,
        Remembered {
            width,
            height,
            maximized,
            details,
            zoom,
        },
    ))
}

fn find(text: &str, path: &str) -> Option<Remembered> {
    text.lines()
        .filter_map(parse)
        .find(|(at, _)| *at == path)
        .map(|(_, seen)| seen)
}

/// `old` with `path`'s line first and any earlier one for it gone, cut to [`KEPT`].
fn updated(old: &str, path: &str, seen: Remembered) -> String {
    let mut out = line(path, seen);
    for kept in old
        .lines()
        .filter(|l| parse(l).is_some_and(|(at, _)| at != path))
        .take(KEPT - 1)
    {
        out.push_str(kept);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEEN: Remembered = Remembered {
        width: 1200,
        height: 800,
        maximized: false,
        details: true,
        zoom: 1.25,
    };

    #[test]
    fn a_document_is_remembered_once_and_most_recent_first() {
        let text = updated("", "/a.ods", SEEN);
        let text = updated(&text, "/b\tc.odt", SEEN);
        let moved = Remembered { zoom: 2.0, ..SEEN };
        let text = updated(&text, "/a.ods", moved);
        assert_eq!(find(&text, "/a.ods"), Some(moved));
        assert_eq!(
            find(&text, "/b\tc.odt"),
            Some(SEEN),
            "a tab in a path survives"
        );
        assert_eq!(text.lines().count(), 2);
        assert!(text.starts_with("1200\t800\t0\t1\t2\t/a.ods\n"));
        assert_eq!(find(&text, "/never.ods"), None);
    }

    #[test]
    fn the_oldest_falls_off_and_nonsense_is_skipped() {
        let mut text = String::from("garbage\n0\t0\t0\t0\t1\t/zero.ods\n");
        for n in 0..=KEPT {
            text = updated(&text, &format!("/{n}.ods"), SEEN);
        }
        assert_eq!(text.lines().count(), KEPT);
        assert_eq!(find(&text, "/0.ods"), None);
        assert!(!text.contains("garbage") && !text.contains("zero"));
    }

    #[test]
    fn a_window_is_recalled_for_the_same_document_however_it_was_named() {
        let dir = std::env::temp_dir().join(format!("grind-window-{}", std::process::id()));
        let store = dir.join("state").join("windows");
        std::fs::create_dir_all(&dir).unwrap();
        let document = dir.join("book.ods");
        std::fs::write(&document, "").unwrap();
        assert_eq!(recall_at(&store, &document), None);
        remember_at(&store, &document, SEEN).unwrap();
        let roundabout = dir.join("state").join("..").join("book.ods");
        assert_eq!(recall_at(&store, &roundabout), Some(SEEN));
        assert_eq!(key(&roundabout), key(&document));
        assert!(key(&document).ends_with("book.ods"));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(key(Path::new("/no/such/book.ods")), "/no/such/book.ods");
    }

    /// A line with no size, or a zoom that is not a positive number, is nonsense.
    #[test]
    fn only_a_window_with_a_size_and_a_zoom_is_remembered() {
        assert!(parse("1\t1\t0\t0\t0.5\t/a").is_some());
        for nonsense in [
            "0\t1\t0\t0\t1\t/a",
            "1\t0\t0\t0\t1\t/a",
            "1\t1\t0\t0\t0\t/a",
            "1\t1\t0\t0\tinf\t/a",
            "1\t1\t0\t0\tNaN\t/a",
            "-1\t-1\t0\t0\t1\t/a",
        ] {
            assert_eq!(parse(nonsense), None, "{nonsense:?}");
        }
    }

    #[test]
    fn it_is_kept_where_the_platform_keeps_state() {
        let vars = |name: &str| match name {
            "XDG_STATE_HOME" => Some("/state".into()),
            "HOME" => Some("/home/me".into()),
            "LOCALAPPDATA" => Some("C:\\Local".into()),
            _ => None,
        };
        let path = store(vars).unwrap();
        assert!(path.ends_with("grind/windows"), "{path:?}");
        assert_eq!(store(|_| None), None);
    }
}
