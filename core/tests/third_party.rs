// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The third-party list's generator *and* its check (`doc/third-party.md`).
//!
//! Writes `core/src/third_party/data.rs` from what is actually there — never from a list
//! somebody keeps — and fails whenever the file it would write differs from the one checked in,
//! **rewriting it as it fails**, so a dependency added, removed or bumped is one `cargo test`
//! and one `git diff` to review. What it reads:
//!
//! 1. `cargo metadata`, walked from **every workspace member that builds a binary or a wasm
//!    module** along *normal* dependency edges, on every platform at once — so a new shell is
//!    covered without being named, and the list is the union of what all of them link. Build
//!    and dev dependencies are left out, and what `cargo tree` says no build links: they are
//!    never in an artifact.
//! 2. Each crate's own licence files, verbatim, out of the crate as Cargo unpacked it. A crate
//!    that ships none gets the standard text of a licence it states, from `LICENSES/`, and
//!    says so.
//! 3. [`EXTRAS`]: what Cargo does not know about — the bundled fonts and the Rust standard
//!    library. A *new* such thing cannot slip past: every file REUSE says is under a licence
//!    other than ours must be claimed by an extra or be on [`NOT_SHIPPED`], and REUSE's own
//!    lint (CI) already insists every file says what it is under.
//!
//! It also refuses a licence nobody has looked at: every crate's stated licence must be
//! satisfiable from [`ALLOWED`], which is a list of licences checked against AGPL-3.0-or-later.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

/// Licences a component may be used under here — each one checked as compatible with
/// distributing the suite under AGPL-3.0-or-later. A crate whose stated licence cannot be
/// satisfied from this list fails the test: adding to it is a decision, not a chore.
const ALLOWED: &[&str] = &[
    "0BSD",
    "Apache-2.0",
    "Apache-2.0 WITH LLVM-exception",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "BSL-1.0",
    "CC0-1.0",
    "ISC",
    "LGPL-2.1-or-later",
    "MIT",
    "MPL-2.0",
    "MPL-2.0+",
    "OFL-1.1",
    "Unicode-3.0",
    "Unicode-DFS-2016",
    "Unlicense",
    "WTFPL",
    "Zlib",
];

/// Paths whose files are never part of anything shipped, so a licence other than ours there
/// is not a component: the vendored specifications, test fixtures, the CI's own recipe.
const NOT_SHIPPED: &[&str] = &[
    "doc/",
    "ci/",
    "LICENSES/",
    "cli/tests/",
    "sheet/tests/",
    "text/tests/",
    "xlsx/tests/",
    "docx/tests/",
    "print/tests/",
    "grammar/tests/",
    // The documents the Windows shell's drive types into.
    "ui_win32/drive/",
    // The Craft corpus's recorded probe statuses: test data for a CI job (`doc/craft-corpus.md`).
    "scripts/craft-corpus/",
    // The container recipe: it builds an image of `grind`, and nothing of it is in one.
    "Containerfile.cli",
    // How the browser images are built and run: nothing of it is in one.
    "deploy/",
    // The Ansible collection that installs the released packages; it is in none of them.
    "packaging/ansible/",
    // The GitHub Action that downloads the released CLI into somebody else's workflow.
    "action.yml",
    // Work items and agent skills: prose about the repository, in no package.
    "issues/",
    ".claude/",
];

/// Our own files under a licence other than the suite's **on purpose**, as path prefixes — so
/// they are not a third-party component and have no place on the list an About shows.
/// `REUSE.toml`'s opening comment is the rule that decides which licence each one has.
///
/// `cli/templates/` is what `grind init` writes into somebody else's project (`doc/init.md`):
/// a starter script, its data and editor settings. CC0 so that a project started from them owes
/// nothing to this one's licence — a model somebody writes by editing the starter is theirs, not
/// a derivative of AGPL code. `examples/`, `.vscode/` and `.helix/` are MIT for the same reason
/// with a line of credit kept; the READMEs, CONTRIBUTING.md, CHANGELOG.md, CLAUDE.md and
/// AGENTS.md are prose, so CC-BY-4.0, and the AppStream metainfo is CC0 because the format asks
/// for a permissive `metadata_license`. The user guide is prose too, compiled into every binary
/// for its Help menu.
const OURS_OTHERWISE: &[&str] = &[
    "cli/templates/",
    "open/starters/",
    "doc/user-guide.fodt",
    "examples/",
    // Attached to each release beside the component it runs, and meant to be copied.
    "scripts/grind-wasi",
    ".vscode/",
    ".helix/",
    "README",
    "images/",
    "CONTRIBUTING.md",
    "CHANGELOG.md",
    "CLAUDE.md",
    "AGENTS.md",
    "editors/vscode/README.md",
    "ui_sheet_gtk/data/io.github.fwilhe2.Sheet.metainfo.xml",
    "ui_text_gtk/data/io.github.fwilhe2.Text.metainfo.xml",
];

/// A component Cargo does not know about.
struct Extra {
    name: &'static str,
    version: &'static str,
    licence: &'static str,
    source: &'static str,
    kind: &'static str,
    /// The REUSE paths it accounts for, spelled exactly as `REUSE.toml` spells them.
    paths: &'static [&'static str],
    /// Its notice: the copyright lines (read from the files where they carry them) and then
    /// the licence's text from `LICENSES/`.
    notice: fn(&Path) -> String,
}

const EXTRAS: &[Extra] = &[
    Extra {
        name: "Liberation Fonts",
        version: "2.1.5",
        licence: "OFL-1.1",
        source: "https://github.com/liberationfonts/liberation-fonts",
        kind: "Font",
        paths: &["print/fonts/*.ttf"],
        notice: |root| {
            let mut lines = BTreeSet::new();
            for font in files_in(&root.join("print/fonts")) {
                let bytes = std::fs::read(&font).unwrap();
                let copyright = font_name(&bytes, 0)
                    .unwrap_or_else(|| panic!("{} names no copyright", font.display()));
                lines.insert(copyright);
            }
            let mut text = lines.into_iter().collect::<Vec<_>>().join("\n");
            text.push_str("\n\n");
            text.push_str(&licence_text(root, "OFL-1.1"));
            text
        },
    },
    // The hyphenation patterns (doc/page-model.md), held to AGPL-3.0-or-later by
    // hand as the dictionaries below are.
    Extra {
        name: "English hyphenation patterns (hyph_en_US)",
        version: "2.8.10",
        licence: "LGPL-2.1-or-later",
        source: "https://github.com/hunspell/hyphen",
        kind: "Dictionary",
        paths: &["print/hyphenation/hyph_en_US.dic"],
        notice: |root| {
            format!(
                "hyph_en_US.dic, from ushyphmax.tex by Gerard D.C. Kuiken and the TUGboat \
                 hyphenation exception log, prepared for libhyphen by László Németh.\n\n\
                 Offered under the GNU GPL version 2, the GNU LGPL version 2.1 or later, or the \
                 MPL 1.1; used here under the LGPL, unmodified.\n\n{}",
                licence_text(root, "LGPL-2.1-or-later")
            )
        },
    },
    Extra {
        name: "German hyphenation patterns (hyph_de_DE)",
        version: "0.20060120",
        licence: "LGPL-2.1-or-later",
        source: "https://www.tug.org/tex-archive/language/hyphenation/dehyphn.tex",
        kind: "Dictionary",
        paths: &["print/hyphenation/hyph_de_DE.dic"],
        notice: |root| {
            format!(
                "hyph_de_DE.dic, based on the TeX hyphenation tables dehyphn.tex (revision 31), \
                 converted by Marco Huggenberger and revised by Daniel Naber.\n\n\
                 Under the GNU LGPL; used here unmodified.\n\n{}",
                licence_text(root, "LGPL-2.1-or-later")
            )
        },
    },
    // The spelling dictionaries (doc/spelling.md). Not crates, so not held to ALLOWED by the
    // walk above; checked against AGPL-3.0-or-later by hand instead, which is what the comment
    // on each annotation in REUSE.toml records.
    Extra {
        name: "SCOWL English dictionary (en_US)",
        version: "2020.12.07",
        licence: "LicenseRef-SCOWL",
        source: "https://github.com/wooorm/dictionaries/tree/main/dictionaries/en",
        kind: "Dictionary",
        paths: &[
            "spell/dictionaries/en-US.aff",
            "spell/dictionaries/en-US.dic",
        ],
        notice: |root| licence_text(root, "LicenseRef-SCOWL"),
    },
    Extra {
        name: "igerman98 German dictionary (de_DE)",
        version: "20161207",
        licence: "GPL-2.0-only OR GPL-3.0-only",
        source: "https://github.com/wooorm/dictionaries/tree/main/dictionaries/de",
        kind: "Dictionary",
        paths: &[
            "spell/dictionaries/de-DE.aff",
            "spell/dictionaries/de-DE.dic",
        ],
        notice: |root| {
            format!(
                "igerman98 - dictionaries for German language\n\
                 Copyright (C) 1999-2016 Björn Jacke <bjoern@j3e.de>.\n\n\
                 Offered under the GNU General Public License version 2 or 3; used here under \
                 version 3, unmodified.\n\n{}",
                licence_text(root, "GPL-3.0-only")
            )
        },
    },
    Extra {
        name: "Grammalecte French dictionary (fr_FR)",
        version: "7.5",
        licence: "MPL-2.0",
        source: "https://github.com/wooorm/dictionaries/tree/main/dictionaries/fr",
        kind: "Dictionary",
        paths: &[
            "spell/dictionaries/fr-FR.aff",
            "spell/dictionaries/fr-FR.dic",
        ],
        notice: |root| {
            format!(
                "Dictionnaires orthographiques français, version 7.5\n\
                 Copyright (C) Olivier R. and the Grammalecte contributors. https://grammalecte.net/\n\n\
                 Used here unmodified; its source is the two files named above.\n\n{}",
                licence_text(root, "MPL-2.0")
            )
        },
    },
    Extra {
        name: "RLA-ES Spanish dictionary (es_ES)",
        version: "2.8",
        licence: "GPL-3.0-or-later OR LGPL-3.0-or-later OR MPL-1.1+",
        source: "https://github.com/wooorm/dictionaries/tree/main/dictionaries/es",
        kind: "Dictionary",
        paths: &[
            "spell/dictionaries/es-ES.aff",
            "spell/dictionaries/es-ES.dic",
        ],
        notice: |root| {
            format!(
                "Diccionario para corrección ortográfica en español, versión 2.8\n\
                 Copyright (C) Santiago Bosio and the RLA-ES contributors. https://github.com/sbosio/rla-es\n\n\
                 Offered under the GNU GPL version 3 or later, the GNU LGPL version 3 or later, or \
                 the Mozilla Public License version 1.1 or later; used here under the Mozilla \
                 Public License version 2.0, unmodified.\n\n{}",
                licence_text(root, "MPL-2.0")
            )
        },
    },
    Extra {
        name: "Italian Writing Aids dictionary (it_IT)",
        version: "5.0",
        licence: "GPL-3.0-only",
        source: "https://github.com/wooorm/dictionaries/tree/main/dictionaries/it",
        kind: "Dictionary",
        paths: &[
            "spell/dictionaries/it-IT.aff",
            "spell/dictionaries/it-IT.dic",
        ],
        notice: |root| {
            format!(
                "Estensione linguistica italiana - Italian Writing Aids\n\
                 Copyright (C) 2010-2016 Andrea Pescetti.\n\
                 Portions Copyright (C) 2001-2008 Gianluca Turconi and other authors.\n\n\
                 Used here unmodified.\n\n{}",
                licence_text(root, "GPL-3.0-only")
            )
        },
    },
    Extra {
        name: "European Portuguese dictionary (pt_PT)",
        version: "",
        licence: "GPL-2.0-only OR LGPL-2.1-only OR MPL-1.1",
        source: "https://github.com/wooorm/dictionaries/tree/main/dictionaries/pt-PT",
        kind: "Dictionary",
        paths: &[
            "spell/dictionaries/pt-PT.aff",
            "spell/dictionaries/pt-PT.dic",
        ],
        notice: |root| {
            format!(
                "Portuguese (Portugal) dictionary for Hunspell\n\
                 Copyright (C) 2006-2009 José João de Almeida, Rui Vilela and Alberto Simões. \
                 Departamento de Informática, Universidade do Minho.\n\n\
                 Offered under the GNU GPL version 2, the GNU LGPL version 2.1 or the Mozilla \
                 Public License version 1.1; used here under the GNU LGPL version 2.1, \
                 unmodified.\n\n{}",
                licence_text(root, "LGPL-2.1-only")
            )
        },
    },
    Extra {
        name: "Polish dictionary (pl_PL)",
        version: "2008.12.06",
        licence: "GPL-3.0-only",
        source: "https://github.com/wooorm/dictionaries/tree/main/dictionaries/pl",
        kind: "Dictionary",
        paths: &[
            "spell/dictionaries/pl-PL.aff",
            "spell/dictionaries/pl-PL.dic",
        ],
        notice: |root| {
            format!(
                "Polish spelling dictionary, generated 2008.12.06\n\
                 Copyright (C) 2008 Marek Futrega, Marcin Miłkowski and the Polish Native Lang Project.\n\n\
                 Offered under the GPL, the LGPL, the MPL and Creative Commons ShareAlike, with \
                 no versions named; used here under the GNU GPL version 3, unmodified.\n\n{}",
                licence_text(root, "GPL-3.0-only")
            )
        },
    },
    // `catalog.rs` holds each function's `Syntax:` and `Summary:` lines verbatim from the
    // specification, and OASIS's terms ask for their notice on every derivative work.
    Extra {
        name: "OpenDocument 1.4 Part 4 (OpenFormula), function summaries",
        version: "",
        licence: "LicenseRef-OASIS-IPR",
        source: "https://docs.oasis-open.org/office/OpenDocument/v1.4/",
        kind: "Text",
        paths: &["sheet/src/formula/funcs/catalog.rs"],
        notice: |root| {
            let text = licence_text(root, "LicenseRef-OASIS-IPR");
            let (_, notice) = text
                .split_once("\n----------------------------------------------------------------------------\n")
                .expect("LICENSES/LicenseRef-OASIS-IPR.txt's rule before the notice");
            notice.to_owned()
        },
    },
    // The allocator of the static Linux build, which `libmimalloc-sys` compiles from its own
    // copy of the C sources; the crate's entry names only the crate's author.
    Extra {
        name: "mimalloc",
        version: "3.7.3",
        licence: "MIT",
        source: "https://github.com/microsoft/mimalloc",
        kind: "Library",
        paths: &[],
        notice: |root| mit(root, "2018-2025 Microsoft Corporation, Daan Leijen"),
    },
    Extra {
        name: "Rust standard library",
        version: "",
        licence: "MIT OR Apache-2.0",
        source: "https://github.com/rust-lang/rust",
        kind: "Runtime",
        paths: &[],
        notice: |root| mit(root, "The Rust Project contributors"),
    },
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_owned()
}

const OUT: &str = "core/src/third_party/data.rs";

/// The tag a file states its licence with — spelled in two halves so that REUSE, which reads
/// this file too, does not take the search for one as this file's own.
const TAG: &str = concat!("SPDX-", "License-Identifier:");

#[test]
fn the_third_party_list_is_current() {
    let root = root();
    let written = render(&collect(&root));
    let path = root.join(OUT);
    let checked_in = std::fs::read_to_string(&path).unwrap_or_default();
    if checked_in != written {
        std::fs::write(&path, &written).unwrap();
        panic!(
            "{OUT} was out of date and has been rewritten — review `git diff {OUT}` and commit it \
             (doc/third-party.md)"
        );
    }
}

#[test]
fn everything_reuse_says_is_not_ours_is_on_the_list_or_never_shipped() {
    let root = root();
    let mut claims: Vec<(String, String)> = Vec::new();
    // REUSE.toml's annotations.
    let reuse: toml::Table = std::fs::read_to_string(root.join("REUSE.toml"))
        .unwrap()
        .parse()
        .unwrap();
    for annotation in reuse["annotations"].as_array().unwrap() {
        let licence = annotation["SPDX-License-Identifier"].as_str().unwrap();
        let paths = match &annotation["path"] {
            toml::Value::String(path) => vec![path.clone()],
            toml::Value::Array(paths) => paths
                .iter()
                .map(|p| p.as_str().unwrap().to_owned())
                .collect(),
            other => panic!("{other:?}"),
        };
        for path in paths {
            claims.push((path, licence.to_owned()));
        }
    }
    // Every file's own tag, and every `.license` sidecar's.
    let mut files = Vec::new();
    walk(&root, &mut files);
    for file in files {
        let relative = file
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        if relative == OUT {
            continue;
        }
        let Ok(text) = std::fs::read(&file) else {
            continue;
        };
        let head = String::from_utf8_lossy(&text[..text.len().min(4096)]).into_owned();
        for line in head.lines() {
            if let Some(at) = line.find(TAG) {
                let licence = line[at + TAG.len()..].trim();
                let licence = licence.trim_end_matches("-->").trim();
                let path = relative.trim_suffix(".license");
                claims.push((path.to_owned(), licence.to_owned()));
            }
        }
    }
    let claimed: BTreeSet<&str> = EXTRAS
        .iter()
        .flat_map(|e| e.paths.iter().copied())
        .collect();
    let mut unaccounted = Vec::new();
    for (path, licence) in &claims {
        if licence == "AGPL-3.0-or-later"
            || OURS_OTHERWISE.iter().any(|p| path.starts_with(p))
            || NOT_SHIPPED.iter().any(|p| path.starts_with(p))
            || claimed.contains(path.as_str())
        {
            continue;
        }
        unaccounted.push(format!("{path} ({licence})"));
    }
    assert!(
        unaccounted.is_empty(),
        "under a licence other than ours, and neither on the third-party list (EXTRAS in \
         core/tests/third_party.rs) nor on NOT_SHIPPED:\n  {}",
        unaccounted.join("\n  ")
    );
    // And every path an extra claims is still one REUSE knows, so a claim cannot go stale.
    for path in claimed {
        assert!(
            claims.iter().any(|(p, _)| p == path),
            "EXTRAS claims {path}, which REUSE no longer annotates"
        );
    }
}

#[test]
fn a_licence_expression_is_read_as_spdx_reads_it() {
    let ok = |e: &str| satisfiable(e, &["MIT", "Apache-2.0"]);
    assert!(ok("MIT"));
    assert!(ok("MIT OR GPL-3.0"));
    assert!(ok("MIT/Apache-2.0"));
    assert!(!ok("MIT AND GPL-3.0"));
    assert!(ok("(MIT OR GPL-3.0) AND Apache-2.0"));
    assert!(!ok("GPL-3.0"));
    assert!(satisfiable(
        "Apache-2.0 WITH LLVM-exception",
        &["Apache-2.0 WITH LLVM-exception"]
    ));
}

/// One row of the list, before it is written out.
struct Row {
    name: String,
    version: String,
    licence: String,
    source: String,
    kind: &'static str,
    authors: Vec<String>,
    notices: Vec<String>,
}

/// What `cargo` prints for `args`, run on the workspace.
fn cargo(root: &Path, args: &[&str]) -> Vec<u8> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let output = Command::new(cargo)
        .args(args)
        .current_dir(root)
        .output()
        .expect("cargo runs");
    assert!(
        output.status.success(),
        "cargo {}: {}",
        args[0],
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

/// Every `name v1.2.3` a build links. `cargo metadata` has each crate's features as the tests ask
/// for them, and so crates that only a test's features bring in.
fn linked(root: &Path) -> BTreeSet<String> {
    let tree = "tree --workspace --target all -e normal --prefix none --format {p} --locked";
    let args: Vec<&str> = tree.split(' ').collect();
    let printed = String::from_utf8(cargo(root, &args)).unwrap();
    printed
        .lines()
        .map(|line| line.split(' ').take(2).collect::<Vec<_>>().join(" "))
        .collect()
}

fn collect(root: &Path) -> Vec<Row> {
    let linked = linked(root);
    let args = ["metadata", "--format-version", "1", "--locked"];
    let metadata: Value = serde_json::from_slice(&cargo(root, &args)).unwrap();
    let packages: BTreeMap<&str, &Value> = metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["id"].as_str().unwrap(), p))
        .collect();
    let members: BTreeSet<&str> = metadata["workspace_members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap())
        .collect();
    let nodes: BTreeMap<&str, &Value> = metadata["resolve"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| (n["id"].as_str().unwrap(), n))
        .collect();

    // Every member that produces something a person runs or loads.
    let shipped = |id: &&str| {
        packages[id]["targets"].as_array().unwrap().iter().any(|t| {
            t["kind"]
                .as_array()
                .unwrap()
                .iter()
                .any(|k| k == "bin" || k == "cdylib")
        })
    };
    let mut stack: Vec<&str> = members.iter().copied().filter(shipped).collect();
    assert!(stack.len() >= 6, "every shell and the CLI: {stack:?}");
    let mut reached = BTreeSet::new();
    while let Some(id) = stack.pop() {
        if !reached.insert(id) {
            continue;
        }
        for dep in nodes[id]["deps"].as_array().unwrap() {
            let normal = dep["dep_kinds"]
                .as_array()
                .unwrap()
                .iter()
                .any(|k| k["kind"].is_null());
            if normal {
                stack.push(dep["pkg"].as_str().unwrap());
            }
        }
    }

    let mut rows = Vec::new();
    let mut refused = Vec::new();
    for id in reached.iter().filter(|id| !members.contains(*id)) {
        let package = packages[id];
        let name = package["name"].as_str().unwrap();
        if !linked.contains(&format!("{name} v{}", package["version"].as_str().unwrap())) {
            continue;
        }
        let licence = package["license"].as_str().unwrap_or("").to_owned();
        if !satisfiable(&licence, ALLOWED) {
            refused.push(format!("{name}: {licence:?}"));
            continue;
        }
        let dir = Path::new(package["manifest_path"].as_str().unwrap())
            .parent()
            .unwrap();
        let mut paths: BTreeSet<PathBuf> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && is_licence_file(p))
            .collect();
        if let Some(file) = package["license_file"].as_str() {
            paths.insert(dir.join(file));
        }
        let mut notices: Vec<String> = paths
            .iter()
            .map(|p| normalise(&String::from_utf8_lossy(&std::fs::read(p).unwrap())))
            .filter(|t| !t.is_empty())
            .collect();
        if notices.is_empty() {
            notices.push(stand_in(root, package, &licence));
        }
        rows.push(Row {
            name: name.to_owned(),
            version: package["version"].as_str().unwrap().to_owned(),
            licence,
            source: package["repository"]
                .as_str()
                .or(package["homepage"].as_str())
                .map_or_else(|| format!("https://crates.io/crates/{name}"), str::to_owned),
            kind: "Crate",
            authors: package["authors"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a.as_str().unwrap().to_owned())
                .collect(),
            notices,
        });
    }
    assert!(
        refused.is_empty(),
        "a licence not on ALLOWED in core/tests/third_party.rs — check it against \
         AGPL-3.0-or-later before adding it:\n  {}",
        refused.join("\n  ")
    );
    for extra in EXTRAS {
        rows.push(Row {
            name: extra.name.to_owned(),
            version: extra.version.to_owned(),
            licence: extra.licence.to_owned(),
            source: extra.source.to_owned(),
            kind: extra.kind,
            authors: Vec::new(),
            notices: vec![normalise(&(extra.notice)(root))],
        });
    }
    rows.sort_by(|a, b| {
        (a.name.to_lowercase(), &a.name, &a.version).cmp(&(
            b.name.to_lowercase(),
            &b.name,
            &b.version,
        ))
    });
    rows
}

/// A crate that packages no licence file: the standard text of a licence it states, with its
/// authors as the holders, and a line saying that is what this is.
fn stand_in(root: &Path, package: &Value, licence: &str) -> String {
    let name = package["name"].as_str().unwrap();
    let authors: Vec<&str> = package["authors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    let holders = if authors.is_empty() {
        format!("the {name} authors")
    } else {
        authors.join(", ")
    };
    let said = format!(
        "({name} packages no licence file; this is the standard text of the licence it states.)\n\n"
    );
    if satisfiable(licence, &["MIT"]) || licence.split(['/', ' ', '(', ')']).any(|t| t == "MIT") {
        said + &mit(root, &holders)
    } else if licence
        .split(['/', ' ', '(', ')'])
        .any(|t| t == "Apache-2.0")
    {
        said + &format!("Copyright {holders}\n\n") + &licence_text(root, "Apache-2.0")
    } else {
        panic!("{name} packages no licence file and states {licence:?}, which has no stand-in");
    }
}

fn mit(root: &Path, holders: &str) -> String {
    let text = licence_text(root, "MIT");
    assert!(text.contains("<year> <copyright holders>"));
    text.replace(
        "Copyright (c) <year> <copyright holders>",
        &format!("Copyright (c) {holders}"),
    )
}

fn licence_text(root: &Path, id: &str) -> String {
    std::fs::read_to_string(root.join("LICENSES").join(format!("{id}.txt")))
        .unwrap_or_else(|e| panic!("LICENSES/{id}.txt: {e}"))
}

fn is_licence_file(path: &Path) -> bool {
    let name = path.file_name().unwrap().to_string_lossy().to_lowercase();
    ["licen", "copying", "copyright", "notice", "unlicense"]
        .iter()
        .any(|p| name.starts_with(p))
}

/// Line endings and trailing blanks are not the licence, and differing in them alone would
/// keep two copies of one text apart.
fn normalise(text: &str) -> String {
    let text = text
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    lines.join("\n").trim_matches('\n').to_owned()
}

/// The first line of `notices` that is a copyright statement rather than the licence talking
/// about one, up to the end of its first sentence — or, where none says so, who the crate
/// says its authors are.
fn copyright(notices: &[String], authors: &[String]) -> String {
    for text in notices {
        for line in text.lines() {
            let line = line.trim();
            let lower = line.to_lowercase();
            let year_after = |mark: &str| {
                line.strip_prefix(mark)
                    .is_some_and(|rest| rest.trim_start().starts_with(|c: char| c.is_ascii_digit()))
            };
            let starts = lower.starts_with("copyright") || year_after("(c)") || year_after("©");
            let placeholder = ['<', '[', '{'].iter().any(|c| line.contains(*c));
            let prose = [
                "notice",
                "license",
                "licence",
                "owner",
                "holders",
                "copyright law",
            ]
            .iter()
            .any(|w| lower.contains(w));
            if starts && !placeholder && !prose && line.len() > 10 {
                let mut end = line.len();
                for (at, _) in line.match_indices(". ") {
                    if line[at + 2..].starts_with(|c: char| c.is_uppercase()) {
                        end = at + 1;
                        break;
                    }
                }
                return line[..end].to_owned();
            }
        }
    }
    if authors.is_empty() {
        String::new()
    } else {
        format!("By {}", authors.join(", "))
    }
}

/// Is `expression` satisfiable using only licences in `allowed`?
fn satisfiable(expression: &str, allowed: &[&str]) -> bool {
    let spaced = expression
        .replace('/', " OR ")
        .replace('(', " ( ")
        .replace(')', " ) ");
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    let mut at = 0;
    let answer = or(&tokens, &mut at, allowed);
    answer && at == tokens.len() && !tokens.is_empty()
}

fn or(tokens: &[&str], at: &mut usize, allowed: &[&str]) -> bool {
    let mut any = and(tokens, at, allowed);
    while tokens.get(*at) == Some(&"OR") {
        *at += 1;
        any |= and(tokens, at, allowed);
    }
    any
}

fn and(tokens: &[&str], at: &mut usize, allowed: &[&str]) -> bool {
    let mut all = atom(tokens, at, allowed);
    while tokens.get(*at) == Some(&"AND") {
        *at += 1;
        all &= atom(tokens, at, allowed);
    }
    all
}

fn atom(tokens: &[&str], at: &mut usize, allowed: &[&str]) -> bool {
    match tokens.get(*at) {
        Some(&"(") => {
            *at += 1;
            let inner = or(tokens, at, allowed);
            if tokens.get(*at) == Some(&")") {
                *at += 1;
            }
            inner
        }
        Some(id) => {
            *at += 1;
            let mut id = (*id).to_owned();
            if tokens.get(*at) == Some(&"WITH") {
                id = format!("{id} WITH {}", tokens.get(*at + 1).unwrap_or(&""));
                *at += 2;
            }
            allowed.contains(&id.as_str())
        }
        None => false,
    }
}

/// The text of a font's `name` record `id` (0 is its copyright), from the Windows Unicode
/// record — enough of the OpenType `name` table to read one string.
fn font_name(font: &[u8], id: u16) -> Option<String> {
    let be16 = |at: usize| u16::from_be_bytes([font[at], font[at + 1]]);
    let be32 = |at: usize| u32::from_be_bytes(font[at..at + 4].try_into().unwrap());
    let tables = be16(4) as usize;
    let name = (0..tables)
        .map(|t| 12 + 16 * t)
        .find(|&r| &font[r..r + 4] == b"name")
        .map(|r| be32(r + 8) as usize)?;
    let count = be16(name + 2) as usize;
    let strings = name + be16(name + 4) as usize;
    (0..count).map(|r| name + 6 + 12 * r).find_map(|r| {
        let (platform, encoding, name_id) = (be16(r), be16(r + 2), be16(r + 6));
        (platform == 3 && encoding == 1 && name_id == id).then(|| {
            let (length, offset) = (be16(r + 8) as usize, be16(r + 10) as usize);
            let units: Vec<u16> = font[strings + offset..strings + offset + length]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes(*c))
                .collect();
            String::from_utf16_lossy(&units)
        })
    })
}

fn files_in(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "ttf" || e == "otf"))
        .collect();
    files.sort();
    files
}

/// Every file in the tree that is the project's own, skipping what is built or fetched.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            let skip = name.starts_with('.')
                && ![".github", ".vscode", ".helix"].contains(&name.as_str())
                || ["target", "node_modules", "dist", "pkg"].contains(&name.as_str())
                || ["fuzz/corpus", "fuzz/artifacts"]
                    .iter()
                    .any(|run| path.ends_with(run));
            if !skip {
                walk(&path, out);
            }
        } else {
            out.push(path);
        }
    }
}

fn raw(text: &str) -> String {
    // As few as hold the text, which is what `clippy::needless_raw_string_hashes` asks of the
    // file this writes.
    let mut hashes = 0;
    while text.contains(&format!("\"{}", "#".repeat(hashes))) {
        hashes += 1;
    }
    let fence = "#".repeat(hashes);
    format!("r{fence}\"{text}\"{fence}")
}

fn render(rows: &[Row]) -> String {
    let mut texts: Vec<&str> = Vec::new();
    let mut index = BTreeMap::new();
    let mut out = String::from(
        "// Generated by `core/tests/third_party.rs` from `cargo metadata`, each crate's own\n\
         // licence files and that test's EXTRAS. Do not edit: run `cargo test -p grind-core\n\
         // --test third_party`, which rewrites it (doc/third-party.md).\n\n\
         use super::{Component, Kind};\n\n\
         pub(super) const COMPONENTS: &[Component] = &[\n",
    );
    for row in rows {
        let ids: Vec<String> = row
            .notices
            .iter()
            .map(|text| {
                let id = *index.entry(text.as_str()).or_insert_with(|| {
                    texts.push(text);
                    texts.len() - 1
                });
                id.to_string()
            })
            .collect();
        let _ = write!(
            out,
            "    Component {{\n        name: {:?},\n        version: {:?},\n        licence: {:?},\n        copyright: {:?},\n        source: {:?},\n        kind: Kind::{},\n        notices: &[{}],\n    }},\n",
            row.name,
            row.version,
            row.licence,
            copyright(&row.notices, &row.authors),
            row.source,
            row.kind,
            ids.join(", ")
        );
    }
    out.push_str("];\n\npub(super) const NOTICES: &[&str] = &[\n");
    for text in texts {
        out.push_str("    ");
        out.push_str(&raw(text));
        out.push_str(",\n");
    }
    out.push_str("];\n");
    out
}
