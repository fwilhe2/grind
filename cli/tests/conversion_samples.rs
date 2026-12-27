// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The samples in `examples/headless/` that convert one's own documents, run with this build:
//! `convert.sh`, and the step of each workflow, taken out of its YAML. What runs in a container is
//! `.github/scripts/cli-image-check.sh`'s.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// A folder for this test alone, gone when it ends.
struct Sandbox(PathBuf);

impl Sandbox {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("grind-samples-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Sandbox(dir)
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Documents of every kind, under names that a careless script trips over. The last is damaged.
const DOCUMENTS: [(&str, &str); 6] = [
    ("letter.docx", "docx/tests/data/sample.docx"),
    ("letter.fodt", "text/tests/data/numbered-list.fodt"),
    ("in a folder/the book.XLSX", "xlsx/tests/data/sample.xlsx"),
    ("in a folder/-o.fodt", "text/tests/data/numbered-list.fodt"),
    ("notes.txt", "docx/tests/data/sample.docx"),
    ("damaged.docx", ""),
];

const RESULTS: [&str; 5] = [
    "in a folder/-o.fodt.pdf",
    "in a folder/the book.XLSX.csv",
    "in a folder/the book.XLSX.pdf",
    "letter.docx.pdf",
    "letter.fodt.pdf",
];

fn fill(folder: &Path) {
    for (name, sample) in DOCUMENTS {
        let path = folder.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        if sample.is_empty() {
            std::fs::write(path, "PK\x03\x04 and no more").unwrap();
        } else {
            std::fs::copy(root().join(sample), path).unwrap();
        }
    }
}

/// `command` in `folder`, with this build as the `grind` on `PATH`.
fn run(command: &mut Command, folder: &Path) -> Output {
    let bin = Path::new(env!("CARGO_BIN_EXE_grind")).parent().unwrap();
    let path = std::env::var("PATH").unwrap_or_default();
    command
        .current_dir(folder)
        .env("PATH", format!("{}:{path}", bin.display()))
        .env("GRIND_LANGUAGE", "en")
        .env_remove("CONTAINER")
        .output()
        .expect("bash runs")
}

fn files(folder: &Path, under: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, under, out);
        } else {
            let name = path.strip_prefix(under).unwrap();
            out.push(name.to_str().unwrap().to_owned());
        }
    }
    out.sort();
}

/// Everything but the damaged document is converted, and that one is the failure.
fn holds(output: &Output, results: &Path) {
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(1), "{said}");
    assert!(said.contains("damaged.docx"), "{said}");
    let mut made = Vec::new();
    files(results, results, &mut made);
    assert_eq!(made, RESULTS, "{said}");
    for name in made {
        let bytes = std::fs::read(results.join(&name)).unwrap();
        if Path::new(&name).extension().is_some_and(|e| e == "pdf") {
            assert!(bytes.starts_with(b"%PDF-"), "{name}");
        } else {
            assert!(bytes.starts_with(b"Region,Units\n"), "{name}");
        }
    }
}

#[test]
fn a_folder_is_converted() {
    let dir = Sandbox::new("folder");
    let documents = dir.0.join("my documents");
    fill(&documents);
    // Word's own note that a document is open.
    std::fs::write(documents.join("~$letter.docx"), "me").unwrap();
    let script = root().join("examples/headless/convert.sh");
    let results = dir.0.join("the results");
    let convert = |from: &str| {
        run(
            Command::new("bash")
                .arg(&script)
                .args([from, "the results"]),
            &dir.0,
        )
    };
    holds(&convert("my documents"), &results);
    std::fs::remove_file(documents.join("damaged.docx")).unwrap();
    let again = convert("my documents");
    assert_eq!(again.status.code(), Some(0), "{again:?}");
    assert_ne!(convert("nowhere").status.code(), Some(0));
}

/// The lines of the one block in `sample` that `opens`, without their indentation.
fn block(sample: &str, opens: &str) -> String {
    let text = std::fs::read_to_string(root().join("examples/headless").join(sample)).unwrap();
    let (_, rest) = text.split_once(opens).expect("the step is there");
    let indent = rest.len() - rest.trim_start_matches(' ').len();
    rest.lines()
        .map_while(|line| match line.get(..indent) {
            Some(margin) if margin.trim().is_empty() => Some(format!("{}\n", &line[indent..])),
            _ => None,
        })
        .collect()
}

/// Both workflows convert what a repository holds, in the shell each runs its steps with.
#[test]
fn a_repository_is_converted() {
    let github = block("github-convert.yml", "        run: |\n");
    let gitlab = block("gitlab-ci.yml", "    - |\n");
    assert_eq!(github, gitlab, "the same step in both");
    let dir = Sandbox::new("repository");
    fill(&dir.0);
    for args in [["init", "-q"], ["add", "."]] {
        let git = Command::new("git").args(args).current_dir(&dir.0).status();
        assert!(git.expect("git runs").success());
    }
    std::fs::copy(
        root().join("docx/tests/data/sample.docx"),
        dir.0.join("not in git.docx"),
    )
    .unwrap();
    let step = || run(Command::new("bash").args(["-e", "-c", &github]), &dir.0);
    let results = dir.0.join("results");
    holds(&step(), &results);
    let git = Command::new("git")
        .args(["rm", "-q", "-f", "damaged.docx"])
        .current_dir(&dir.0)
        .status();
    assert!(git.unwrap().success());
    let again = step();
    assert_eq!(again.status.code(), Some(0), "{again:?}");
}
