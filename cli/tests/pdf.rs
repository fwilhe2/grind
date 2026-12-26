// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Pages from the outside (`doc/pdf-export.md`): the page a text document states, how it breaks
//! into pages, the PDF and preview it exports to, and a spreadsheet's PDF.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn grind(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_grind"))
        .args(args)
        .env("GRIND_LOCALE", "none")
        .env("GRIND_LANGUAGE", "en")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("HOME")
        .output()
        .expect("the binary runs")
}

fn ok(args: &[&str]) -> String {
    let output = grind(args);
    assert!(
        output.status.success(),
        "{args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("utf-8")
}

fn writer(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../text/tests/data")
        .join(name)
        .to_string_lossy()
        .into_owned()
}

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("grind-pdf-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("sandbox");
        Sandbox(dir)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn info_names_the_page_a_text_document_states() {
    // Its first paragraph's style names the `HTML` master page, with no next one, so every page
    // is set on that one's 1 cm margins — what LibreOffice prints (`doc/odt-format.md` §5c, 17).
    let info = ok(&["info", &writer("numbered-list.fodt")]);
    assert!(
        info.contains("page\tA4\t210.01 × 297 mm\tmargins 10 10 20 10 mm"),
        "{info}"
    );

    let json = ok(&["--format", "json", "info", &writer("picture.fodt")]);
    assert!(json.contains("\"page\":{"), "{json}");
    assert!(json.contains("\"stated\":true"), "{json}");
    assert!(json.contains("\"width_mm\":215.9"), "{json}");
}

#[test]
fn a_document_stating_no_page_reports_the_a4_it_will_print_on() {
    let dir = Sandbox::new("no-page");
    let file = dir.path("new.fodt");
    ok(&["text", "new", &file]);
    let info = ok(&["info", &file]);
    assert!(
        info.contains("page\tA4\t210 × 297 mm\tmargins 20 20 20 20 mm\t(default)"),
        "{info}"
    );
}

#[test]
fn export_pdf_writes_a_pdf_and_says_what_it_did() {
    let dir = Sandbox::new("export");
    let out = dir.path("list.pdf");
    let said = ok(&["text", "export-pdf", &writer("numbered-list.fodt"), &out]);
    assert!(said.contains("1 page, A4."), "{said}");
    let bytes = std::fs::read(&out).expect("the PDF was written");
    assert!(bytes.starts_with(b"%PDF-"));
    // Twice is the same bytes, which is what lets a PDF live in a test.
    let again = dir.path("again.pdf");
    ok(&["text", "export-pdf", &writer("numbered-list.fodt"), &again]);
    assert_eq!(bytes, std::fs::read(&again).unwrap());
}

#[test]
fn a_spreadsheet_exports_its_sheets_or_the_one_asked_for() {
    let dir = Sandbox::new("sheet");
    let (book, out) = (dir.path("book.fods"), dir.path("book.pdf"));
    ok(&["sheet", "new", &book]);
    ok(&["sheet", "set", &book, "A1", "one"]);
    ok(&["sheet", "add", &book, "Second"]);
    ok(&["sheet", "set", &book, "Second.A60", "two"]);
    let said = ok(&["sheet", "export-pdf", &book, &out]);
    // The second sheet's first page is empty, and an empty page is not printed.
    assert!(said.contains("2 pages, A4."), "{said}");
    let bytes = std::fs::read(&out).expect("the PDF was written");
    assert!(bytes.starts_with(b"%PDF-"));
    ok(&["sheet", "export-pdf", &book, &out]);
    assert_eq!(bytes, std::fs::read(&out).unwrap(), "the same bytes again");

    let one = ["--sheet", "Sheet1", "--paper", "a5-landscape"];
    let said = ok(&[&["sheet", "export-pdf", &book, &out][..], &one].concat());
    assert!(said.contains("1 page, A5"), "{said}");
    let refused = grind(&["sheet", "export-pdf", &book, &out, "--sheet", "Third"]);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("Third"));
}

#[test]
fn what_a_spreadsheet_prints_is_set_and_listed() {
    let dir = Sandbox::new("range");
    let (book, out) = (dir.path("book.fods"), dir.path("book.pdf"));
    ok(&["sheet", "new", &book]);
    ok(&["sheet", "set", &book, "A1", "head"]);
    ok(&["sheet", "set", &book, "A200", "foot"]);
    let pages = |asked: &str| {
        let said = ok(&["sheet", "export-pdf", &book, &out]);
        assert!(said.contains(asked), "{said}");
    };
    ok(&["sheet", "print-range", &book, "A1:B9", "A190:A200"]);
    let listed = ok(&["sheet", "print-range", &book]);
    assert_eq!(listed, "Sheet1\tA1:B9\nSheet1\tA190:A200\n");
    pages("2 pages");
    ok(&["sheet", "print-range", &book, "A:B"]);
    assert_eq!(ok(&["sheet", "print-range", &book]), "Sheet1\tA:B\n");
    ok(&["sheet", "print-repeat", &book, "1:2"]);
    ok(&["sheet", "print-repeat", &book, "A"]);
    let listed = ok(&["sheet", "print-repeat", &book]);
    assert_eq!(listed, "Sheet1\t1:2\nSheet1\tA:A\n");
    ok(&["sheet", "print-range", &book, "--clear", "Sheet1"]);
    ok(&["sheet", "print-repeat", &book, "--clear", "Sheet1"]);
    assert_eq!(ok(&["sheet", "print-range", &book]), "");
    assert_eq!(ok(&["sheet", "print-repeat", &book]), "");
}

#[test]
fn export_pdf_prints_on_the_paper_asked_for_and_only_iso_paper() {
    let dir = Sandbox::new("paper");
    let out = dir.path("a5.pdf");
    let said = ok(&[
        "text",
        "export-pdf",
        &writer("picture.fodt"),
        &out,
        "--paper",
        "a5",
    ]);
    assert!(said.contains("A5."), "{said}");
    let refused = grind(&[
        "text",
        "export-pdf",
        &writer("picture.fodt"),
        &out,
        "--paper",
        "letter",
    ]);
    assert!(!refused.status.success());
    let err = String::from_utf8_lossy(&refused.stderr);
    assert!(err.contains("a4"), "names what it does take: {err}");
}

#[test]
fn export_pdf_in_json_is_the_report() {
    let dir = Sandbox::new("json");
    let out = dir.path("x.pdf");
    let json = ok(&[
        "--format",
        "json",
        "text",
        "export-pdf",
        &writer("numbered-list.fodt"),
        &out,
    ]);
    assert!(json.contains("\"pages\":1"), "{json}");
    assert!(json.contains("\"missing_glyphs\":0"), "{json}");
    assert!(json.contains("\"summary\":\"1 page, A4.\""), "{json}");
}

/// Each page as `n<TAB>first<TAB>end`, addresses a person can hand straight back to
/// `grind text get` — and each page ends where the next begins.
#[test]
fn pages_lists_where_each_page_begins_and_ends() {
    let dir = Sandbox::new("pages");
    let file = dir.path("long.fodt");
    ok(&["text", "new", &file]);
    let paragraph = "All work and no play makes a dull document. ".repeat(80);
    for _ in 0..4 {
        ok(&["text", "insert", &file, "--text", &paragraph]);
    }
    let pages = ok(&["text", "pages", &file]);
    let rows: Vec<Vec<&str>> = pages.lines().map(|l| l.split('\t').collect()).collect();
    assert!(rows.len() >= 2, "{pages}");
    assert_eq!(rows[0][0], "1");
    assert_eq!(rows[0][1], "p1+0");
    for [prev, next] in rows.array_windows() {
        assert_eq!(prev[2], next[1], "{pages}");
    }
    // A smaller page holds less, so the same document takes more of them.
    let a6 = ok(&["text", "pages", &file, "--paper", "a6"]);
    assert!(a6.lines().count() > rows.len(), "{a6}");
}

/// Where a caret is and what a click means, from the command line (rule 4): the two answer
/// each other.
#[test]
fn locate_says_where_a_caret_is_and_hit_takes_it_back() {
    let dir = Sandbox::new("locate");
    let file = dir.path("long.fodt");
    ok(&["text", "new", &file]);
    let paragraph = "All work and no play makes a dull document. ".repeat(80);
    for _ in 0..4 {
        ok(&["text", "insert", &file, "--text", &paragraph]);
    }
    let spot = ok(&["text", "locate", &file, "p4+1500", "--bundled-fonts"]);
    let fields: Vec<&str> = spot.trim().split('\t').collect();
    assert_eq!(fields.len(), 4, "{spot}");
    let page: usize = fields[0].parse().unwrap();
    assert!(page >= 2, "{spot}");
    let (x, top, height): (f32, f32, f32) = (
        fields[1].parse().unwrap(),
        fields[2].parse().unwrap(),
        fields[3].parse().unwrap(),
    );
    let middle = (top + height / 2.0).to_string();
    let back = ok(&[
        "text",
        "hit",
        &file,
        "--page",
        fields[0],
        &x.to_string(),
        &middle,
        "--bundled-fonts",
    ]);
    assert_eq!(back.trim(), "p4+1500");
    // Far below the last line of the last page is the document's end.
    let last = ok(&["text", "pages", &file, "--bundled-fonts"])
        .lines()
        .count();
    let end = ok(&[
        "text",
        "hit",
        &file,
        "--page",
        &last.to_string(),
        "500",
        "830",
        "--bundled-fonts",
    ]);
    assert_eq!(end.trim(), format!("p5+{}", paragraph.chars().count()));
}

/// A page as a PNG at a resolution — the preview, from the command line (rule 4).
#[test]
fn preview_draws_one_page_as_a_png() {
    let dir = Sandbox::new("preview");
    let out = dir.path("p1.png");
    ok(&[
        "text",
        "preview",
        &writer("numbered-list.fodt"),
        &out,
        "--dpi",
        "36",
    ]);
    let png = std::fs::read(&out).expect("the PNG was written");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    // The IHDR's width and height: half of A4's points at 36 dpi.
    let be = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
    assert_eq!((be(16), be(20)), (297, 420));

    let past = grind(&[
        "text",
        "preview",
        &writer("numbered-list.fodt"),
        &out,
        "--page",
        "2",
    ]);
    assert!(!past.status.success());
    assert!(
        String::from_utf8_lossy(&past.stderr).contains("1 page"),
        "says how many there are"
    );
}

/// `--bundled-fonts` sets everything in the faces compiled in, so the same document gives the
/// same PDF on any machine — and a family only the machine might have is reported as substituted.
#[test]
fn bundled_fonts_ignore_the_machine() {
    let dir = Sandbox::new("bundled");
    let file = dir.path("g.fodt");
    ok(&["text", "new", &file]);
    ok(&["text", "insert", &file, "--text", "Set in a face"]);
    ok(&[
        "text",
        "format",
        &file,
        "p2",
        "--font",
        "Grind Test Face That Nobody Has",
    ]);
    let out = dir.path("g.pdf");
    let said = ok(&["text", "export-pdf", &file, &out, "--bundled-fonts"]);
    assert!(
        said.contains("\u{201c}Grind Test Face That Nobody Has\u{201d} set in Liberation Serif."),
        "{said}"
    );
}
