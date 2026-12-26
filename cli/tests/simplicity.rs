// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The ratchets of `doc/simplicity.md`: public modules per library crate, cargo features,
//! milestone tags in comments, and long functions. Each count must equal its ceiling, so lowering one is a commit
//! that lowers the ceiling with it and raising one fails here.

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if !name.starts_with('.') && name != "target" && name != "node_modules" {
                rust_files(&path, out);
            }
        } else if name.ends_with(".rs") {
            out.push(path);
        }
    }
}

fn sources(dir: &str) -> Vec<(PathBuf, String)> {
    let mut paths = Vec::new();
    rust_files(&root().join(dir), &mut paths);
    paths
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(&path).expect("reads");
            (path, text)
        })
        .collect()
}

/// `pub mod` lines per library crate's `src/`. Rule 4: a module is public when another crate
/// calls into it.
const PUB_MODS: &[(&str, usize)] = &[
    ("build", 8),
    ("core", 24),
    ("docx", 0),
    ("grammar", 1),
    ("lsp", 0),
    ("ooxml", 3),
    ("open", 0),
    ("print", 9),
    ("server", 1),
    ("sheet", 43),
    ("spell", 2),
    ("text", 29),
    ("xlsx", 5),
];

/// The compiler holds the rest of rule 4, in each library crate that asks it to. Not in
/// `[workspace.lints]`: in a binary every `pub` is unreachable.
#[test]
fn every_library_crate_asks_for_unreachable_pub() {
    for (krate, _) in PUB_MODS {
        let lib = root().join(krate).join("src/lib.rs");
        let text = std::fs::read_to_string(&lib).unwrap();
        assert!(
            text.contains("\n#![warn(unreachable_pub)]\n"),
            "{} lacks `#![warn(unreachable_pub)]`",
            lib.display()
        );
    }
}

#[test]
fn public_modules_only_get_fewer() {
    let mut wrong = Vec::new();
    for &(krate, ceiling) in PUB_MODS {
        let count: usize = sources(&format!("{krate}/src"))
            .iter()
            .map(|(_, text)| {
                text.lines()
                    .filter(|line| line.trim_start().starts_with("pub mod "))
                    .count()
            })
            .sum();
        if count != ceiling {
            wrong.push(format!("{krate}: {count} `pub mod`, ceiling {ceiling}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "lower the ceiling when a module stops being public, and do not raise it: {wrong:#?}"
    );
}

/// The only cargo features in the workspace, each one a platform that needs the other answer:
/// the browser has no system fonts and fetches its dictionaries rather than carrying seven.
const FEATURES: &[(&str, &[&str])] = &[
    (
        "print",
        &[
            "default",
            "bundled-fonts",
            "bundled-hyphenation",
            "system-fonts",
        ],
    ),
    ("spell", &["default", "bundled"]),
];

#[test]
fn no_cargo_feature_beyond_the_ones_a_platform_needs() {
    let mut found: Vec<(String, Vec<String>)> = Vec::new();
    for entry in std::fs::read_dir(root()).expect("workspace").flatten() {
        let manifest = entry.path().join("Cargo.toml");
        let Ok(text) = std::fs::read_to_string(&manifest) else {
            continue;
        };
        let mut lines = text.lines().skip_while(|line| line.trim() != "[features]");
        if lines.next().is_none() {
            continue;
        }
        let names = lines
            .take_while(|line| !line.starts_with('['))
            .filter_map(|line| {
                let (name, _) = line.split_once('=')?;
                (!line.trim_start().starts_with('#')).then(|| name.trim().to_owned())
            })
            .collect();
        found.push((entry.file_name().to_string_lossy().into_owned(), names));
    }
    found.sort();
    let allowed: Vec<(String, Vec<String>)> = FEATURES
        .iter()
        .map(|(krate, names)| {
            (
                (*krate).to_owned(),
                names.iter().map(|name| (*name).to_owned()).collect(),
            )
        })
        .collect();
    assert_eq!(found, allowed, "doc/simplicity.md rule 3");
}

/// Comments naming a milestone — `PM`, `SV` or `DX` and its number: history, which is git's
/// (rule 5).
const MILESTONE_TAGS: usize = 0;

fn milestone_tags(line: &str) -> usize {
    let bytes = line.as_bytes();
    let mut count = 0;
    for prefix in ["PM", "SV", "DX"] {
        let mut from = 0;
        while let Some(at) = line[from..].find(prefix) {
            let start = from + at;
            let end = start + prefix.len();
            let digits = bytes[end..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
            let before = start.checked_sub(1).map(|i| bytes[i]);
            let after = bytes.get(end + digits);
            if (1..=2).contains(&digits)
                && !before.is_some_and(|b| b.is_ascii_alphanumeric())
                && !after.is_some_and(u8::is_ascii_alphanumeric)
            {
                count += 1;
            }
            from = end;
        }
    }
    count
}

#[test]
fn comments_name_no_more_milestones() {
    let mut all = Vec::new();
    rust_files(&root(), &mut all);
    assert!(all.len() > 200, "found {} files", all.len());
    let count: usize = all
        .iter()
        .map(|path| {
            std::fs::read_to_string(path)
                .expect("reads")
                .lines()
                .filter(|line| line.trim_start().starts_with("//"))
                .map(milestone_tags)
                .sum::<usize>()
        })
        .sum();
    assert_eq!(
        count, MILESTONE_TAGS,
        "lower MILESTONE_TAGS when a tag goes, and say what the code does instead of adding one"
    );
}

#[test]
fn a_tag_is_a_prefix_and_one_or_two_digits() {
    assert_eq!(milestone_tags("// PM7 and SV2, then DX10"), 3);
    assert_eq!(milestone_tags("// MPM7, PM123, PMX, SPM1"), 0);
}

/// Functions of more than 200 lines, and the lines of the longest one, over every crate.
const LONG_FUNCTIONS: usize = 51;
const LONGEST_FUNCTION: usize = 1048;

/// Every function's name and length, from its `fn` line to the brace that closes it: in formatted
/// code, the first `}` alone at the same depth.
fn functions(text: &str) -> Vec<(String, usize)> {
    let lines: Vec<&str> = text.lines().collect();
    let depth = |line: &str| line.len() - line.trim_start().len();
    let mut found = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let mut words = line.split_whitespace();
        let qualifier = |word: &&str| {
            word.starts_with("pub") || matches!(*word, "const" | "unsafe" | "extern" | "\"system\"")
        };
        if words.find(|word| !qualifier(word)) != Some("fn") {
            continue;
        }
        // No body, or all of it on this line.
        if line.ends_with([';', '}']) {
            continue;
        }
        let name = words.next().unwrap_or_default();
        let name = name.split(['(', '<']).next().unwrap_or_default();
        // A signature over several lines with no body ends in `;` at its own depth.
        let end = lines[at..]
            .iter()
            .position(|end| depth(end) == depth(line) && (end.trim() == "}" || end.ends_with(';')));
        if let Some(end) = end
            && lines[at + end].trim() == "}"
        {
            found.push((name.to_owned(), end + 1));
        }
    }
    found
}

#[test]
fn long_functions_only_get_shorter() {
    let mut long: Vec<(usize, String)> = sources("")
        .iter()
        .flat_map(|(path, text)| {
            let path = path.display().to_string();
            functions(text)
                .into_iter()
                .map(move |(name, lines)| (lines, format!("{path}: {name}")))
        })
        .filter(|(lines, _)| *lines > 200)
        .collect();
    long.sort();
    long.reverse();
    let longest = long.first().map_or(0, |(lines, _)| *lines);
    assert!(
        (long.len(), longest) == (LONG_FUNCTIONS, LONGEST_FUNCTION),
        "{} functions of more than 200 lines, the longest {longest}; the ceilings are \
         {LONG_FUNCTIONS} and {LONGEST_FUNCTION}. Split what grew, or lower the ceiling:\n{long:#?}",
        long.len(),
    );
}

#[test]
fn a_function_is_measured_to_its_own_brace() {
    let text = "impl A {\n    pub(crate) fn a(\n        x: u8,\n    ) {\n        if x {\n        }\n    }\n}\nfn b();\nfn c() {}\n";
    assert_eq!(functions(text), [("a".to_owned(), 6)]);
}
