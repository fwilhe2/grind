// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a document says about itself, from the outside (`doc/metadata.md`): `grind meta`,
//! the name the settings give it, and what `--anonymous` takes out of a save and a PDF.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("grind-meta-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("sandbox");
        Sandbox(dir)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }

    /// The binary with this sandbox as its settings directory and no account name to find.
    fn grind(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_grind"))
            .args(args)
            .env("GRIND_LOCALE", "none")
            .env("GRIND_LANGUAGE", "en")
            .env_remove("HOME")
            .env_remove("USER")
            .env_remove("LOGNAME")
            .env_remove("SOURCE_DATE_EPOCH")
            .env("XDG_CONFIG_HOME", self.path("config"))
            .output()
            .expect("the binary runs")
    }

    fn ok(&self, args: &[&str]) -> String {
        let output = self.grind(args);
        assert!(
            output.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).expect("utf-8")
    }

    fn copy(&self, writer_document: &str) -> String {
        let from = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../text/tests/data")
            .join(writer_document);
        let to = self.path(writer_document);
        std::fs::copy(from, &to).expect("copied");
        to
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn meta_sets_each_field_and_prints_them_all() {
    let dir = Sandbox::new("set");
    for (app, file) in [
        ("sheet", dir.path("book.fods")),
        ("text", dir.path("letter.odt")),
    ] {
        dir.ok(&[app, "new", &file]);
        assert_eq!(
            dir.ok(&["meta", &file]),
            "",
            "a new document says nothing about itself"
        );
        let shown = dir.ok(&[
            "meta",
            &file,
            "--title",
            "Q3 & Q4",
            "--keyword",
            "sales",
            "--keyword",
            "report",
            "--author",
            "Jane Example",
        ]);
        assert_eq!(
            shown,
            "title\tQ3 & Q4\nkeywords\tsales, report\nauthor\tJane Example\nsaved by\tJane Example\n"
        );
        // One field at a time, the others left alone; an empty value removes one.
        dir.ok(&["meta", &file, "--title", ""]);
        let json = dir.ok(&["--format", "json", "meta", &file]);
        assert!(json.contains("\"title\":null"), "{json}");
        assert!(
            json.contains("\"keywords\":[\"sales\",\"report\"]"),
            "{json}"
        );
        dir.ok(&["meta", &file, "--no-author", "--no-keywords"]);
        assert_eq!(dir.ok(&["meta", &file]), "");
        // And the document still opens as what it was.
        dir.ok(&["info", &file]);
    }
}

#[test]
fn a_bare_author_is_the_name_the_settings_hold() {
    let dir = Sandbox::new("identity");
    let file = dir.path("letter.fodt");
    dir.ok(&["text", "new", &file]);
    // No name set and no account to ask: refused, nothing written.
    assert!(!dir.grind(&["meta", &file, "--author"]).status.success());
    assert_eq!(dir.ok(&["settings", "get", "identity.name"]), "\n");
    dir.ok(&["settings", "set", "identity.name", "  Jane   Example "]);
    dir.ok(&["meta", &file, "--author"]);
    assert!(dir.ok(&["meta", &file]).contains("author\tJane Example\n"));
    // Anonymous, a name is refused rather than written and scrubbed again.
    dir.ok(&["settings", "set", "identity.anonymous", "on"]);
    assert!(
        !dir.grind(&["meta", &file, "--author", "Max"])
            .status
            .success()
    );
    dir.ok(&["settings", "unset", "identity.anonymous"]);
    dir.ok(&["settings", "unset", "identity.name"]);
    assert_eq!(dir.ok(&["settings", "get", "identity.name"]), "\n");
    assert_eq!(dir.ok(&["settings", "get", "identity.anonymous"]), "off\n");
}

#[test]
fn an_anonymous_save_takes_out_what_writer_put_in() {
    let dir = Sandbox::new("scrub");
    let file = dir.copy("edited-default-paragraph-style.odt");
    let before = dir.ok(&["meta", &file]);
    assert!(before.contains("created\t") && before.contains("generator\tLibreOffice"));
    // Named, an edit keeps what the file says about itself.
    dir.ok(&["text", "set", &file, "p1", "One more."]);
    assert_eq!(dir.ok(&["meta", &file]), before);
    // Anonymous, the same edit takes all of it out.
    dir.ok(&[
        "--anonymous",
        "text",
        "type",
        &file,
        "p1+9",
        " And one more.",
    ]);
    assert_eq!(dir.ok(&["meta", &file]), "");
    // The text is all there.
    let text = dir.ok(&["text", "view", &file]);
    assert!(
        text.contains("One more.") && text.contains("And one more."),
        "{text}"
    );
}

#[test]
fn a_pdf_carries_the_documents_metadata_anonymous_no_author_and_bare_nothing() {
    let dir = Sandbox::new("pdf");
    let file = dir.path("report.fodt");
    dir.ok(&["text", "new", &file]);
    dir.ok(&["text", "set", &file, "p1", "Hello."]);
    dir.ok(&[
        "meta",
        &file,
        "--title",
        "Quarterly",
        "--author",
        "Jane Example",
    ]);
    let pdf = dir.path("report.pdf");
    dir.ok(&["text", "export-pdf", &file, &pdf, "--bundled-fonts"]);
    let named = String::from_utf8_lossy(&std::fs::read(&pdf).expect("written")).into_owned();
    assert!(named.contains("Quarterly") && named.contains("Jane Example"));

    dir.ok(&[
        "--anonymous",
        "text",
        "export-pdf",
        &file,
        &pdf,
        "--bundled-fonts",
    ]);
    let anonymous = String::from_utf8_lossy(&std::fs::read(&pdf).expect("written")).into_owned();
    assert!(
        anonymous.contains("Quarterly"),
        "the title is the document's, not the person's"
    );
    assert!(!anonymous.contains("Jane"));
    assert!(
        anonymous.contains("2026-01-01"),
        "the fixed date, in the XMP"
    );

    dir.ok(&[
        "text",
        "export-pdf",
        &file,
        &pdf,
        "--bundled-fonts",
        "--without-properties",
    ]);
    let bare = String::from_utf8_lossy(&std::fs::read(&pdf).expect("written")).into_owned();
    assert!(!bare.contains("Quarterly"), "no title");
    assert!(!bare.contains("Jane"), "no author");
    assert!(!bare.contains("report"), "not even the file's name");
    assert!(bare.contains("2026-01-01"), "the fixed date");
}
