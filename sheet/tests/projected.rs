// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The projection, held whole: `tests/data/projected/*.grind` as a person might write them, each
//! with the document grind writes for it in a `.out` beside it, and what is said of each mistake
//! in `mistakes.txt` in `mistakes.out`.
//!
//! A spelling that is meant to change: read the file the failing test writes under `target/`, then
//! copy it over the old one.

use std::path::{Path, PathBuf};

use grind_sheet::projection::{project, read};

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/projected")
}

/// The file under `target/` that `now` was written to, when it is not what `path` holds.
fn changed(path: &Path, now: &str) -> Option<PathBuf> {
    if std::fs::read_to_string(path).unwrap_or_default() == now {
        return None;
    }
    let new = Path::new(env!("CARGO_TARGET_TMPDIR")).join(path.file_name().unwrap());
    std::fs::write(&new, now).unwrap();
    Some(new)
}

#[test]
fn a_document_is_written_back_in_one_spelling() {
    let mut documents = 0;
    let mut new = Vec::new();
    for entry in std::fs::read_dir(data()).unwrap() {
        let path = entry.unwrap().path();
        if path
            .extension()
            .is_none_or(|extension| extension != "grind")
        {
            continue;
        }
        let written = std::fs::read_to_string(&path).unwrap();
        let document = read(&written).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let projected = project(&document).into_text();
        new.extend(changed(&path.with_extension("out"), &projected));
        // What grind writes, it writes again.
        let again = project(&read(&projected).unwrap()).into_text();
        assert_eq!(again, projected, "{}", path.display());
        documents += 1;
    }
    assert!(documents > 0);
    assert_eq!(new, Vec::<PathBuf>::new());
}

#[test]
fn every_mistake_is_told() {
    use std::fmt::Write as _;
    let mut told = String::new();
    for line in std::fs::read_to_string(data().join("mistakes.txt"))
        .unwrap()
        .lines()
    {
        let answer = match read(&format!("grind spreadsheet\n{line}\n")) {
            Ok(_) => "reads".to_owned(),
            Err(error) => error.to_string(),
        };
        writeln!(told, "{line}\n    {answer}").unwrap();
    }
    assert_eq!(changed(&data().join("mistakes.out"), &told), None);
}
