// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! **Every binary the suite has is packaged**, checked the way R11 is checked in
//! `build/tests/manifest.rs`: read the manifests and the workflow, and fail the build.
//!
//! The bug this exists to prevent already happened once. `grind-text-gtk` was built by
//! CI, tested, linted and documented, and the packaging workflow produced packages for
//! the other three binaries — so the word processor was a shell somebody could run from a
//! checkout and not one anybody could install, and nothing said so. A shell with no `.deb` is
//! invisible in exactly the way `doc/plan.md` rule 4 says a capability with no CLI verb is, and
//! for the same reason: the omission is silent.
//!
//! The workflow read here is `artifacts.yml`, which absorbed the former `packaging.yml` when
//! the release builds were consolidated: one `cargo build --release` per platform, with the
//! packages and the sizes as later steps of the same job. What that changed
//! for this file is that `cargo deb` is now invoked with `--no-build` — it packages the
//! binary that job already built rather than building a second one — so the assertion below
//! looks for `cargo deb -p <package>` as a *prefix*, and the flag order in the workflow is
//! `-p` first for exactly that reason.
//!
//! **Why this lives in `cli/tests/`.** The rule is suite-level rather than any one app's, and
//! the two GTK crates are deliberately outside `cargo build --workspace`'s path (they need
//! `libgtk-4-dev`), so a guard living in `ui_text_gtk/tests/` would not run in the job that
//! gates every push. `cli/tests/parity.rs` is the other suite-level ratchet and reads other
//! crates' sources for the same reason.
//!
//! Everything is `include_str!`, so it is read at *compile* time and cannot pass by looking in
//! the wrong place at runtime.

const WORKSPACE: &str = include_str!("../../Cargo.toml");
const WORKFLOW: &str = include_str!("../../.github/workflows/artifacts.yml");

/// A crate that ships a binary: its directory, its package name, the binary that lands in
/// `/usr/bin`, and its manifest.
struct Packaged {
    dir: &'static str,
    package: &'static str,
    binary: &'static str,
    manifest: &'static str,
}

const PACKAGED: [Packaged; 4] = [
    Packaged {
        dir: "cli",
        package: "grind-cli",
        binary: "grind",
        manifest: include_str!("../Cargo.toml"),
    },
    Packaged {
        dir: "ui_sheet_gtk",
        package: "grind-sheet-gtk",
        binary: "grind-sheet-gtk",
        manifest: include_str!("../../ui_sheet_gtk/Cargo.toml"),
    },
    Packaged {
        dir: "ui_text_gtk",
        package: "grind-text-gtk",
        binary: "grind-text-gtk",
        manifest: include_str!("../../ui_text_gtk/Cargo.toml"),
    },
    Packaged {
        dir: "ui_tui",
        package: "grind-tui",
        binary: "grind-tui",
        manifest: include_str!("../../ui_tui/Cargo.toml"),
    },
];

/// The suite's meta-package (`suite/`): a package of its own, depending on every packaged binary's
/// package and shipping none.
const META: &str = include_str!("../../suite/Cargo.toml");

/// The members that ship no binary, each with the reason. A crate here is *not* a package that
/// was forgotten.
const UNPACKAGED: [(&str, &str); 18] = [
    (
        "suite",
        "the meta-package: no binary, and its own test below holds it to the other four",
    ),
    ("core", "a library"),
    ("sheet", "a library"),
    ("text", "a library"),
    ("build", "a library"),
    (
        "server",
        "a library: `grind serve`, inside the `grind` binary",
    ),
    (
        "xlsx",
        "a library, and a dependency of the binaries that open workbooks",
    ),
    (
        "docx",
        "a library, and a dependency of the binaries that open Word documents",
    ),
    (
        "ooxml",
        "a library: the container layer under the two import filters",
    ),
    (
        "open",
        "a library: what opening a file means, shared by the shells",
    ),
    (
        "print",
        "a library, and a dependency of the binaries that set pages",
    ),
    (
        "spell",
        "a library — the dictionaries — and a dependency of the binaries that check spelling",
    ),
    (
        "grammar",
        "a library — the built-in grammar checker — and a dependency of the binaries that check grammar",
    ),
    (
        "lsp",
        "a library — the language server — that ships inside `grind` as `grind lsp`, not as a binary",
    ),
    (
        "ui_web_print",
        "the browser shell's second wasm module, served beside it as files",
    ),
    (
        "ui_web",
        "a wasm bundle served as files, not installed from a repository",
    ),
    // Not deferred work: a `.deb` or `.rpm` of a `.exe` would install something no Linux machine
    // runs. `artifacts.yml`'s `windows` job builds and uploads it; what Windows packaging means is
    // `doc/windows-shell.md`'s, and belongs in a guard of its own.
    (
        "ui_win32",
        "a Windows executable; artifacts.yml builds and uploads it, and a .deb would be unrunnable",
    ),
    // The same, one platform over: a Mach-O binary in a `.deb` runs nowhere it installs. Its
    // packaging — the `.app`, the DMG, signing — is `doc/macos-shell.md`'s, checked on a macOS
    // runner.
    (
        "ui_mac",
        "a macOS application; built on a macOS runner, and a .deb would be unrunnable",
    ),
];

/// A GUI shell also ships the three files a desktop needs to know it exists, under its own
/// reverse-DNS app ID (`doc/suite.md`, "One binary per document type — for GTK only").
struct Desktop {
    package: &'static str,
    binary: &'static str,
    id: &'static str,
    entry: &'static str,
    /// The media types this application claims, both forms of its one document type.
    mime: [&'static str; 2],
    /// The media types it opens by importing — Excel workbooks and CSV/TSV
    /// (`grind_sheet::csv::open`): listed so a file manager offers it for them, never made their
    /// default — no package here writes a `mimeapps.list`.
    imports: &'static [&'static str],
}

const DESKTOPS: [Desktop; 2] = [
    Desktop {
        package: "grind-sheet-gtk",
        binary: "grind-sheet-gtk",
        id: "io.github.fwilhe2.Sheet",
        entry: include_str!("../../ui_sheet_gtk/data/io.github.fwilhe2.Sheet.desktop"),
        mime: [
            "application/vnd.oasis.opendocument.spreadsheet",
            "application/vnd.oasis.opendocument.spreadsheet-flat-xml",
        ],
        imports: &[
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            "application/vnd.ms-excel.sheet.macroEnabled.12",
            "text/csv",
            "text/tab-separated-values",
        ],
    },
    Desktop {
        package: "grind-text-gtk",
        binary: "grind-text-gtk",
        id: "io.github.fwilhe2.Text",
        entry: include_str!("../../ui_text_gtk/data/io.github.fwilhe2.Text.desktop"),
        mime: [
            "application/vnd.oasis.opendocument.text",
            "application/vnd.oasis.opendocument.text-flat-xml",
        ],
        // A workbook is a spreadsheet: the word processor's window hands one to Sheet rather
        // than claiming it. Markdown opens as itself and saves back as Markdown
        // (`doc/markdown.md`); a Word document is imported (`doc/docx-import.md`).
        imports: &[
            "text/markdown",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            "application/vnd.ms-word.document.macroEnabled.12",
        ],
    },
];

/// The three files a GUI shell installs, pulled in at compile time so a deleted one is a build
/// failure rather than a package that ships an `Icon=` pointing at nothing. Only their
/// existence is the assertion; `desktop-file-validate` and `appstreamcli validate` are what
/// check their contents, and neither is a thing to make `cargo test` depend on.
const INSTALLED: [&str; 4] = [
    include_str!("../../ui_sheet_gtk/data/io.github.fwilhe2.Sheet.metainfo.xml"),
    include_str!("../../ui_sheet_gtk/data/icons/hicolor/scalable/apps/io.github.fwilhe2.Sheet.svg"),
    include_str!("../../ui_text_gtk/data/io.github.fwilhe2.Text.metainfo.xml"),
    include_str!("../../ui_text_gtk/data/icons/hicolor/scalable/apps/io.github.fwilhe2.Text.svg"),
];

/// The Linux job's release build, which is the one line naming every packaged binary at once.
///
/// `artifacts.yml` has more than one `cargo build --release`, so this says which it means: only
/// the Linux job builds a GTK shell.
fn release_line() -> &'static str {
    let mut lines = WORKFLOW.lines().filter(|line| {
        line.contains("cargo build --release") && line.contains("-p grind-sheet-gtk")
    });
    let line = lines
        .next()
        .expect("artifacts.yml's linux job builds the binaries before packaging them");
    assert!(
        lines.next().is_none(),
        "more than one release build in artifacts.yml names grind-sheet-gtk, so this test cannot \
         tell which one the packaging steps read"
    );
    line
}

/// Both package formats, for every binary. `cargo deb` and `cargo generate-rpm` read different
/// blocks and are invoked differently — `-p` is a *package* name for one and a *path* for the
/// other — so each is asserted in the spelling its own tool takes.
#[test]
fn every_binary_is_built_by_the_packaging_workflow() {
    for crate_ in PACKAGED {
        let (dir, package) = (crate_.dir, crate_.package);
        assert!(
            crate_.manifest.contains("[package.metadata.deb]"),
            "{dir}/Cargo.toml has no [package.metadata.deb], so `cargo deb -p {package}` has \
             nothing to read"
        );
        assert!(
            crate_.manifest.contains("[package.metadata.generate-rpm]"),
            "{dir}/Cargo.toml has no [package.metadata.generate-rpm]"
        );
        assert!(
            crate_
                .manifest
                .contains(&format!("target/release/{}", crate_.binary)),
            "{dir}/Cargo.toml's assets do not name target/release/{}, so the package would \
             ship no binary",
            crate_.binary
        );

        assert!(
            WORKFLOW.contains(&format!("cargo deb -p {package}")),
            "artifacts.yml does not run `cargo deb -p {package}`, so {package} builds \
             everywhere except where somebody could install it"
        );
        assert!(
            WORKFLOW.contains(&format!("cargo generate-rpm -p {dir}")),
            "artifacts.yml does not run `cargo generate-rpm -p {dir}` (that tool takes the \
             directory, not the package name)"
        );
        assert!(
            release_line().contains(&format!("-p {package}")),
            "artifacts.yml's linux job does not build {package} in release, so neither \
             `cargo deb --no-build` nor `cargo generate-rpm -p {dir}` would find a binary. \
             That one line is what both packagers read, which is why it exists at all"
        );
    }
}

/// The installed `grind serve` has its page: both packages of the CLI carry the browser shell to
/// where it looks, and the job that makes them has it from the job that builds it.
#[test]
fn the_cli_carries_the_page_it_serves() {
    let manifest = PACKAGED[0].manifest;
    for asset in [
        r#"["../ui_web/dist/**/*", "usr/share/grind/web/", "644"]"#,
        r#"{ source = "ui_web/dist/**/*", dest = "/usr/share/grind/web/", mode = "644" }"#,
    ] {
        assert!(manifest.contains(asset), "cli/Cargo.toml lacks {asset}");
    }
    let linux = WORKFLOW.split_once("\n  linux:").expect("the linux job").1;
    let packaging = linux.find("cargo deb -p grind-cli").unwrap();
    assert!(linux[..packaging].contains("needs: wasm"));
    assert!(linux[..packaging].contains("name: grind-web\n          path: ui_web/dist"));
    assert!(
        linux[..packaging].contains("find ui_web/dist -name '*.gz' -delete"),
        "the packages carry every file of the page twice"
    );
    assert!(include_str!("../src/main.rs").contains(r#"join("share/grind/web")"#));
}

/// `apt install grind` installs the suite: the meta-package is built in both formats by the
/// workflow, and depends on **every** packaged binary's package, at exactly its own version —
/// a fifth application added to [`PACKAGED`] and forgotten here would install everything but it.
#[test]
fn the_meta_package_installs_every_application() {
    assert!(
        WORKFLOW.contains("cargo deb -p grind --no-build"),
        "artifacts.yml does not build the meta-package's .deb"
    );
    assert!(
        WORKFLOW.contains("cargo generate-rpm -p suite"),
        "artifacts.yml does not build the meta-package's .rpm"
    );
    let depends = META
        .lines()
        .find(|line| line.starts_with("depends = "))
        .expect("the .deb's depends line");
    let requires = META
        .split_once("[package.metadata.generate-rpm.requires]")
        .expect("the .rpm's requires block")
        .1;
    for crate_ in PACKAGED {
        assert!(
            depends.contains(&format!("{} (= ", crate_.package)),
            "the meta-package's .deb does not depend on {} at its version",
            crate_.package
        );
        assert!(
            requires.contains(&format!("{} = \"= ", crate_.package)),
            "the meta-package's .rpm does not require {} at its version",
            crate_.package
        );
    }
}

/// The meta-package pins its applications at the workspace's own version as packaged — `-dev`
/// as `~dev`, which dpkg and rpm sort before the release, and the release `-1` — by
/// `scripts/set-version.sh`. A version changed by hand and not there leaves `grind` uninstallable.
#[test]
fn the_meta_package_pins_the_workspace_version() {
    let version = WORKSPACE
        .lines()
        .find_map(|line| line.strip_prefix("version = \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .expect("the workspace declares its version");
    let pinned = format!("{}-1", version.replacen('-', "~", 1));
    for crate_ in PACKAGED {
        for pin in [
            format!("{} (= {pinned})", crate_.package),
            format!("{} = \"= {pinned}\"", crate_.package),
        ] {
            assert!(
                META.contains(&pin),
                "suite/Cargo.toml lacks `{pin}`: run scripts/set-version.sh {version}"
            );
        }
    }
}

/// `flatpak list` and the software centres show the version the AppStream metainfo names.
#[test]
fn the_metainfo_names_the_workspace_version() {
    let version = WORKSPACE
        .lines()
        .find_map(|line| line.strip_prefix("version = \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .expect("the workspace declares its version");
    let release = format!("<release version=\"{}\" ", version.replacen('-', "~", 1));
    for (app, text) in [("Sheet", INSTALLED[0]), ("Text", INSTALLED[2])] {
        assert!(
            text.contains(&release),
            "io.github.fwilhe2.{app}.metainfo.xml lacks `{release}`: run scripts/set-version.sh {version}"
        );
    }
}

/// The VS Code extension carries the suite's version, the number alone.
#[test]
fn the_vscode_extension_has_the_workspace_version() {
    let version = WORKSPACE
        .lines()
        .find_map(|line| line.strip_prefix("version = \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .expect("the workspace declares its version");
    let number = version
        .split_once('-')
        .map_or(version, |(number, _)| number);
    for (file, text) in [
        (
            "package.json",
            include_str!("../../editors/vscode/package.json"),
        ),
        (
            "package-lock.json",
            include_str!("../../editors/vscode/package-lock.json"),
        ),
    ] {
        assert!(
            text.contains(&format!("\n    \"version\": \"{number}\",")),
            "editors/vscode/{file} is not at {number}: run scripts/set-version.sh {version}"
        );
    }
}

/// The vacuity guard, [`build/tests/manifest.rs`]'s second test in this file's terms: a new
/// shell added to the workspace and to neither list here would leave this file passing while
/// checking one crate fewer, which is how a ratchet quietly stops.
#[test]
fn every_member_of_the_workspace_is_accounted_for() {
    let members = WORKSPACE
        .split_once("members = [")
        .expect("the workspace lists its members")
        .1
        .split_once(']')
        .expect("that list ends")
        .0;
    let members: Vec<&str> = members
        .split(',')
        .map(|entry| entry.trim().trim_matches('"'))
        .filter(|entry| !entry.is_empty())
        .collect();
    assert!(
        members.len() >= 9,
        "the workspace has more than a few crates"
    );

    for member in members {
        let packaged = PACKAGED.iter().any(|crate_| crate_.dir == member);
        let exempt = UNPACKAGED.iter().any(|(dir, _)| *dir == member);
        assert!(
            packaged || exempt,
            "{member} is in the workspace and in neither list here. If it ships a binary, add \
             it to PACKAGED and to artifacts.yml; if it does not, add it to UNPACKAGED with \
             the reason."
        );
    }
}

/// What a desktop reads. `Exec=` naming something other than the installed binary is a packaging
/// bug no build catches; `Exec=sheet-gtk` once sat in the spreadsheet's entry unnoticed.
#[test]
fn each_gui_shell_declares_itself_to_the_desktop() {
    for app in DESKTOPS {
        let (id, package) = (app.id, app.package);
        assert!(
            app.entry.contains(&format!("Exec={} %f", app.binary)),
            "{id}.desktop's Exec= does not run `{} %f`, which is the binary the package puts \
             in /usr/bin",
            app.binary
        );
        assert!(
            app.entry.contains(&format!("Icon={id}")),
            "{id}.desktop's Icon= is not the app ID, so the installed icon is not found"
        );
        for media in app.mime {
            assert!(
                app.entry.contains(media),
                "{id}.desktop does not claim {media}, so double-clicking one of those files \
                 does not open {package} (doc/suite.md, \"Mime types\")"
            );
        }
        for media in app.imports {
            assert!(
                app.entry.contains(media),
                "{id}.desktop does not list {media}, so a file manager does not offer \
                 {package} for a file it can import"
            );
        }
        let listed = app
            .entry
            .lines()
            .find_map(|line| line.strip_prefix("MimeType="))
            .expect("a MimeType= line");
        for media in listed.split(';').filter(|m| !m.is_empty()) {
            assert!(
                app.mime.contains(&media) || app.imports.contains(&media),
                "{id}.desktop lists {media}, which this test does not know it opens"
            );
        }
        // The entry names an icon and an AppStream component; the package has to actually
        // carry them, or an installed application has no icon and does not appear in GNOME
        // Software. That the files exist at all is [`INSTALLED`], at compile time.
        let manifest = PACKAGED
            .iter()
            .find(|crate_| crate_.package == package)
            .expect("a GUI shell is a packaged crate");
        for asset in [
            format!("data/{id}.desktop"),
            format!("data/{id}.metainfo.xml"),
            format!("data/icons/hicolor/scalable/apps/{id}.svg"),
        ] {
            assert!(
                manifest.manifest.contains(&asset),
                "{}/Cargo.toml's packaging assets do not include {asset}",
                manifest.dir
            );
        }
    }

    for file in INSTALLED {
        assert!(!file.trim().is_empty(), "an installed data file is empty");
    }
}

/// The Debian copyright file every `.deb` installs, and the licence text it must carry.
const COPYRIGHT: &str = include_str!("../../packaging/copyright");
const AGPL: &str = include_str!("../../LICENSES/AGPL-3.0-or-later.txt");

/// What a software centre shows before somebody installs a package: a long description and a
/// licence it can read. GNOME Software takes both from the package itself for a local file —
/// it does not open the AppStream metainfo inside — so a `.deb` with no `extended-description`
/// was one line of text, and a copyright file that was the licence pasted under a `License:`
/// line was not the machine-readable format its first line claimed.
#[test]
fn every_deb_describes_itself_and_states_its_licence() {
    for (dir, manifest) in PACKAGED
        .iter()
        .map(|crate_| (crate_.dir, crate_.manifest))
        .chain([("suite", META)])
    {
        assert!(
            manifest.contains("extended-description = \"\"\""),
            "{dir}/Cargo.toml's .deb has no extended-description, so it is described by its \
             summary alone"
        );
        assert!(
            manifest.contains("license-file = [\"../packaging/copyright\", \"0\"]"),
            "{dir}/Cargo.toml's .deb does not install packaging/copyright"
        );
        assert!(
            manifest.contains("source = \"../LICENSES/AGPL-3.0-or-later.txt\""),
            "{dir}/Cargo.toml's .rpm does not ship the licence's text"
        );
    }

    // deb822: the full text is a continuation of the stand-alone `License:` paragraph — every
    // line indented by one space, an empty one spelled ` .` — and must be the licence verbatim.
    let (_, text) = COPYRIGHT
        .split_once("\n\nLicense: AGPL-3.0-or-later\n")
        .expect("packaging/copyright has a stand-alone License paragraph for the AGPL");
    let unfolded: Vec<&str> = text
        .lines()
        .map(|line| {
            let line = line
                .strip_prefix(' ')
                .expect("a continuation line is indented");
            if line == "." { "" } else { line }
        })
        .collect();
    let original: Vec<&str> = AGPL.lines().map(str::trim_end).collect();
    assert_eq!(
        unfolded, original,
        "packaging/copyright's licence text differs from LICENSES/AGPL-3.0-or-later.txt"
    );
    assert!(COPYRIGHT.starts_with(
        "Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/\n"
    ));
    assert!(COPYRIGHT.contains("\n\nFiles: *\n"));
}
