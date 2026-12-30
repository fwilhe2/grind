// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What opening a file means, the same in every shell: an ODF document is read as it is, a
//! Markdown file too, as a Markdown document that saves as Markdown (`doc/markdown.md`), and an
//! Excel workbook, a Word document or a CSV is **imported** — converted to flat ODF under an ODF
//! name (`budget.xlsx` → `budget.fods`) and opened as a new, unsaved document with no path, so
//! nothing can write ODF over the file it came from.
//!
//! A workbook and a Word document are known by their bytes; CSV and Markdown, being plain text
//! with no signature, by their name, asked only after the bytes have said they are not ODF.

#![warn(unreachable_pub)]

mod recalculating;
mod recovery;

use grind_core::tr;
use grind_core::{DocumentKind, Form};
use std::path::Path;

pub use recalculating::{RECALCULATION_WORKER, Recalculated, Recalculating};

/// How a Markdown file's pictures are found, so a shell needs no `grind-text` to pass one.
pub use recovery::{
    Copier, Keeper, Left, RECOVERY_WORKER, Taken, ago, copy_sheet, copy_text, left_behind,
    recovery_folder, recovery_pause,
};

pub use grind_text::commonmark::{Resolve, beside, nowhere};

/// The stack a worker thread needs, which is the main thread's: the readers and the formulas recurse,
/// and a thread has 2 MiB unless told otherwise.
pub const READER_STACK: usize = 8 << 20;

/// The language to speak: the setting's or a variable's, else the one Windows itself is shown in.
#[must_use]
pub fn language() -> Option<String> {
    #[cfg(windows)]
    return grind_core::language_or(windows_language);
    #[cfg(not(windows))]
    grind_core::language_or(|| None)
}

/// The language Windows itself is shown in, as a locale's name.
#[cfg(windows)]
#[expect(unsafe_code, reason = "Windows says its language by no safe call")]
fn windows_language() -> Option<String> {
    use windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};

    // LOCALE_NAME_MAX_LENGTH.
    let mut name = [0u16; 85];
    // SAFETY: the first takes nothing, and the second writes at most the length it is given.
    let written =
        unsafe { LCIDToLocaleName(u32::from(GetUserDefaultUILanguage()), Some(&mut name), 0) };
    let len = usize::try_from(written).ok()?.checked_sub(1)?;
    Some(String::from_utf16_lossy(name.get(..len)?))
}

/// Say everything in `language` from now on, as the setting `language` names it. `false` for
/// English, which is what the code says already.
pub fn speak(language: Option<&str>) -> bool {
    let Some(catalogue) = language.and_then(catalogue) else {
        return false;
    };
    // A test reads each catalogue, so one that is built in can be read.
    grind_core::speak(grind_core::Catalogue::read(catalogue).unwrap_or_default());
    true
}

/// The catalogue of `language`, a `.po` file; none for English.
#[must_use]
pub fn catalogue(language: &str) -> Option<&'static str> {
    (language == "de").then_some(include_str!("../../po/de.po"))
}

/// A file imported to flat ODF, for `App::open_bytes`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Imported {
    /// Which application opens it.
    pub kind: DocumentKind,
    /// The ODF name it goes by — the original's, with an ODF extension, directories kept.
    pub name: String,
    /// Flat ODF.
    pub odf: Vec<u8>,
    /// What did not come across, in one sentence for a notice that stays until dismissed —
    /// `None` when everything did, and a shell then says nothing.
    pub warning: Option<String>,
    /// The whole import report, a finding a line, for a window's Import Report.
    pub report: String,
}

/// Whether these bytes are a workbook.
#[must_use]
pub(crate) fn is_workbook(bytes: &[u8]) -> bool {
    grind_xlsx::sniff(bytes)
}

/// Whether these bytes are a Word document.
#[must_use]
pub fn is_word(bytes: &[u8]) -> bool {
    grind_docx::sniff(bytes)
}

/// Whether `name` is a CSV or TSV to import: bytes that are neither ODF nor a workbook, under a
/// delimited name (`grind_sheet::csv::is_delimited_name`).
#[must_use]
pub(crate) fn is_delimited(name: &str, bytes: &[u8]) -> bool {
    !is_workbook(bytes)
        && grind_core::kind(bytes).is_none()
        && grind_sheet::csv::is_delimited_name(name)
}

/// Whether `name` is a Markdown file: bytes that are not ODF, under a Markdown name
/// (`grind_text::commonmark::is_markdown_name`).
#[must_use]
pub fn is_markdown(name: &str, bytes: &[u8]) -> bool {
    grind_core::kind(bytes).is_none() && grind_text::commonmark::is_markdown_name(name)
}

/// Which application opens a file: an ODF document's own kind, or the kind its import makes —
/// `None` for bytes that are neither.
#[must_use]
pub fn kind(name: &str, bytes: &[u8]) -> Option<DocumentKind> {
    grind_core::kind(bytes).or(if is_workbook(bytes) || is_delimited(name, bytes) {
        Some(DocumentKind::Spreadsheet)
    } else if is_word(bytes) || is_markdown(name, bytes) {
        Some(DocumentKind::Text)
    } else {
        None
    })
}

/// Import a file, or `None` when it is not one to import — ODF, Markdown, or anything unknown,
/// for the caller to read as it is (a Markdown file's pictures through `App::open_markdown`).
/// `name` is what the result is named after, and is also how a CSV is recognised.
#[must_use]
pub fn import(name: &str, bytes: &[u8]) -> Option<Result<Imported, String>> {
    if grind_xlsx::sniff(bytes) {
        return Some(
            grind_xlsx::open(bytes)
                .map(|(odf, report)| Imported {
                    kind: DocumentKind::Spreadsheet,
                    name: grind_xlsx::suggested_name(name),
                    odf,
                    warning: report.warning(file_name(name)),
                    report: report.log(file_name(name)),
                })
                .map_err(|e| format!("{name}: {e}")),
        );
    }
    if grind_docx::sniff(bytes) {
        return Some(
            grind_docx::open(bytes)
                .map(|(odf, report)| Imported {
                    kind: DocumentKind::Text,
                    name: grind_docx::suggested_name(name),
                    odf,
                    warning: report.warning(file_name(name)),
                    report: report.log(file_name(name)),
                })
                .map_err(|e| format!("{name}: {e}")),
        );
    }
    if grind_core::kind(bytes).is_some() {
        return None;
    }
    grind_sheet::csv::open(name, bytes).map(|opened| {
        opened.map(|o| Imported {
            kind: DocumentKind::Spreadsheet,
            name: o.name,
            odf: o.odf,
            warning: None,
            report: o.summary,
        })
    })
}

/// The name Save As proposes for a document no file holds yet, an import's or `Untitled`: its
/// ODF extension swapped for the one of `form`, the setting `document-form`.
#[must_use]
pub fn save_name(name: &str, kind: DocumentKind, form: Form) -> String {
    let stem = match Form::named_by(Path::new(name)) {
        Some(Form::Flat | Form::Package) => name.rsplit_once('.').map_or(name, |(stem, _)| stem),
        _ => name,
    };
    format!("{stem}.{}", form.extension(kind))
}

/// The name to offer for a spreadsheet nobody has named, without its extension: its title, or its
/// first row with anything in it when that is one text rather than column headings.
#[must_use]
pub fn named_after_sheet(app: &grind_sheet::App) -> Option<String> {
    let titled = app.meta().title.as_deref().and_then(name_from);
    titled.or_else(|| {
        let cells = app.get_viewport(0, 0..20, 0..20).ok()?;
        let filled = |row: u32| -> Vec<u32> {
            let holds = |col: &u32| cells.text(row, *col).is_some_and(|text| !text.is_empty());
            (0..20).filter(holds).collect()
        };
        let (row, cols) = (0..20)
            .map(|row| (row, filled(row)))
            .find(|(_, cols)| !cols.is_empty())?;
        let [only] = cols[..] else {
            return None;
        };
        match cells.get(row, only)? {
            grind_sheet::CellValue::Text(_) => name_from(cells.text(row, only)?),
            _ => None,
        }
    })
}

/// [`named_after_sheet`] for a text document: its title, or its first paragraph with text in it.
#[must_use]
pub fn named_after_text(app: &grind_text::App) -> Option<String> {
    let titled = app.meta().title.as_deref().and_then(name_from);
    titled.or_else(|| {
        let blocks = app.get_viewport(0..20);
        let first = blocks.iter().find(|block| !block.text.trim().is_empty())?;
        name_from(&first.text)
    })
}

/// A file name out of a title: what no file system refuses, at most sixty characters, cut at a
/// word.
fn name_from(title: &str) -> Option<String> {
    const LONGEST: usize = 60;
    let plain: String = title
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let mut name = String::new();
    for word in plain.split_whitespace() {
        let longer = name.chars().count() + usize::from(!name.is_empty()) + word.chars().count();
        if longer > LONGEST {
            break;
        }
        if !name.is_empty() {
            name.push(' ');
        }
        name.push_str(word);
    }
    let name = name.trim_matches(['.', ' ']);
    (!name.is_empty()).then(|| name.to_owned())
}

/// What every shell says over a document whose file ended in the middle (`App::is_cut_short`).
#[must_use]
pub fn cut_short(name: &str) -> String {
    let name = file_name(name);
    tr!(
        "{name} ends in the middle: it is damaged, and only its beginning could be read. Saving over it keeps just what is shown here.",
        name = name
    )
}

/// The last component of `name`, which is what a warning calls the file.
fn file_name(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

/// The text of a file this build opens, ODF, Markdown or imported, in reading order: a text
/// document's blocks one per line ([`grind_text::Document::text`]), a spreadsheet's sheets row
/// by row ([`grind_sheet::Document::text`]). `None` for bytes it does not open. Reads nothing but
/// `bytes`: a Markdown file's pictures are not looked for.
#[must_use]
pub fn text(name: &str, bytes: &[u8]) -> Option<Result<String, String>> {
    let (kind, imported) = match import(name, bytes) {
        Some(Ok(imported)) => (imported.kind, Some(imported.odf)),
        Some(Err(e)) => return Some(Err(e)),
        None => (kind(name, bytes)?, None),
    };
    let odf = imported.as_deref().unwrap_or(bytes);
    let text = match kind {
        DocumentKind::Text => grind_text::open_bytes(name, odf)
            .map(|doc| doc.text())
            .map_err(|e| e.to_string()),
        DocumentKind::Spreadsheet => grind_sheet::read_bytes(name, odf)
            .map(|doc| doc.text())
            .map_err(|e| e.to_string()),
        DocumentKind::Presentation => return None,
    };
    Some(text.map_err(|e| format!("{name}: {e}")))
}

/// What a file dropped on a window does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropped {
    /// It opens, as File ▸ Open would open it: a document read as it is or imported.
    Open,
    /// It is a picture, put into the text document at the caret.
    Insert,
    /// Neither a document nor, over a text document, a picture: the window refuses it.
    Refuse,
}

/// What dropping the file `name` holding `bytes` on a window showing `onto` does — `None` for a
/// window with no document, the welcome screen.
#[must_use]
pub fn dropped(name: &str, bytes: &[u8], onto: Option<DocumentKind>) -> Dropped {
    if onto == Some(DocumentKind::Text) && grind_text::picture::mime(bytes).is_some() {
        Dropped::Insert
    } else if kind(name, bytes).is_some() {
        Dropped::Open
    } else {
        Dropped::Refuse
    }
}

/// What a window says when it refuses a dropped file ([`Dropped::Refuse`]).
#[must_use]
pub fn refusal(name: &str, onto: Option<DocumentKind>) -> String {
    let name = file_name(name);
    if onto == Some(DocumentKind::Text) {
        tr!(
            "{name} is neither a document grind opens nor a picture to put in this one.",
            name = name
        )
    } else {
        tr!("{name} is not a document grind opens.", name = name)
    }
}

/// [`import`] for a file on disk, named after its path.
#[must_use]
pub fn import_file(path: &Path, bytes: &[u8]) -> Option<Result<Imported, String>> {
    import(&path.display().to_string(), bytes)
}

/// A file read, imported and parsed with no window: what a worker thread hands a shell.
pub struct Opened {
    pub document: Document,
    /// Set for an import, its `odf` spent: the document is new and unsaved, with no path for Save
    /// to write back over.
    pub imported: Option<Imported>,
}

/// A document of either kind.
pub enum Document {
    /// For `grind_sheet::App::open_document`.
    Sheet(Box<grind_sheet::Document>),
    /// In an `App` of its own, which can be laid out before `grind_text::App::take_over`.
    Text(Box<grind_text::App>),
}

/// Why a file did not open.
#[derive(Debug, PartialEq, Eq)]
pub enum Unopened {
    /// It is a document of this kind, not of the one asked for.
    Other(DocumentKind),
    /// The reason, without the file's name.
    Failed(String),
}

impl std::fmt::Display for Unopened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unopened::Other(kind) => f.write_str(&tr!(
                "it is a {kind}",
                kind = grind_core::said(kind.label())
            )),
            Unopened::Failed(why) => f.write_str(why),
        }
    }
}

/// Open the file at `path`: everything slow, touching no window. A shell that shows one kind
/// asks for it, and is told of the other before the file is parsed; bytes that say nothing are
/// then read as the kind asked for, and refused when none was.
pub fn open(path: &Path, asked: Option<DocumentKind>) -> Result<Opened, Unopened> {
    let name = path.display().to_string();
    // An import's own message leads with the file's name, which every shell says itself.
    let failed = |why: String| {
        let bare = why.strip_prefix(&format!("{name}: ")).map(str::to_owned);
        Unopened::Failed(bare.unwrap_or(why))
    };
    let bytes = std::fs::read(path).map_err(|error| failed(error.to_string()))?;
    let found = match (kind(&name, &bytes), asked) {
        (Some(found), Some(asked)) if found != asked => return Err(Unopened::Other(found)),
        (Some(found), _) => found,
        (None, Some(asked)) => asked,
        (None, None) => {
            return Err(failed(
                tr!("not a spreadsheet or text document grind opens").to_owned(),
            ));
        }
    };
    let mut imported = import(&name, &bytes).transpose().map_err(failed)?;
    let odf = imported.as_mut().map(|i| std::mem::take(&mut i.odf));
    let shown = imported.as_ref().map_or(name.as_str(), |i| i.name.as_str());
    let bytes = odf.unwrap_or(bytes);
    let document = match found {
        DocumentKind::Spreadsheet => Document::Sheet(Box::new(
            grind_sheet::read_bytes(shown, &bytes).map_err(|error| failed(error.to_string()))?,
        )),
        DocumentKind::Text => {
            let app = grind_text::App::new();
            // A Markdown file opens as itself, its pictures found beside it.
            app.open_markdown(shown, &bytes, &beside(path))
                .map_err(|error| failed(error.to_string()))?;
            Document::Text(Box::new(app))
        }
        DocumentKind::Presentation => return Err(Unopened::Other(found)),
    };
    Ok(Opened { document, imported })
}

/// The user guide, as `doc/user-guide.fodt` was when this binary was built: what every shell's
/// Help opens, read-only, under [`USER_GUIDE_NAME`].
pub const USER_GUIDE: &[u8] = include_bytes!("../../doc/user-guide.fodt");

/// The name the guide is opened under, and what a window calls it.
pub const USER_GUIDE_NAME: &str = "User Guide.fodt";

/// A document to start from rather than a blank one, which a welcome screen offers as a card.
pub struct Starter {
    /// What the command line calls it: `grind sheet new --from budget`.
    pub id: &'static str,
    pub title: &'static str,
    /// One short line on what is in it: a card two to a row has room for about 26 characters.
    pub detail: &'static str,
    pub kind: DocumentKind,
    /// What a new document from it is called until it is saved.
    pub name: &'static str,
    source: &'static str,
}

/// Every starter, in the order a welcome screen shows them: the spreadsheets, then the text.
pub const STARTERS: [Starter; 4] = [
    Starter {
        id: "budget",
        title: grind_core::tr_later!("Monthly Budget"),
        detail: grind_core::tr_later!("Planned against spent"),
        kind: DocumentKind::Spreadsheet,
        name: "Budget.fods",
        source: include_str!("../starters/budget.grind"),
    },
    Starter {
        id: "shared-expenses",
        title: grind_core::tr_later!("Shared Expenses"),
        detail: grind_core::tr_later!("Who paid and who owes"),
        kind: DocumentKind::Spreadsheet,
        name: "Shared expenses.fods",
        source: include_str!("../starters/shared-expenses.grind"),
    },
    Starter {
        id: "letter",
        title: grind_core::tr_later!("Letter"),
        detail: grind_core::tr_later!("Addresses and a sign-off"),
        kind: DocumentKind::Text,
        name: "Letter.fodt",
        source: include_str!("../starters/letter.grind"),
    },
    Starter {
        id: "meeting-notes",
        title: grind_core::tr_later!("Meeting Notes"),
        detail: grind_core::tr_later!("Agenda, decisions, actions"),
        kind: DocumentKind::Text,
        name: "Meeting notes.fodt",
        source: include_str!("../starters/meeting-notes.grind"),
    },
];

impl Starter {
    /// The starter as a new flat document, its formulas calculated: the bytes a shell opens under
    /// [`Starter::name`]. A spreadsheet spells its numbers in `locale`, as a new one would.
    pub fn document(&self, locale: Option<grind_core::locale::Locale>) -> Result<Vec<u8>, String> {
        let bytes = self.source.as_bytes();
        let failed = |error: &dyn std::fmt::Display| format!("{}: {error}", self.title);
        if self.kind == DocumentKind::Spreadsheet {
            let app = grind_sheet::App::new();
            app.open_bytes(self.name, bytes)
                .and_then(|()| app.set_locale(locale))
                .and_then(|()| app.recalc())
                .and_then(|_| app.save_bytes(Form::Flat))
                .map_err(|error| failed(&error))
        } else {
            let app = grind_text::App::new();
            app.open_bytes(self.name, bytes)
                .and_then(|()| app.save_bytes(Form::Flat))
                .map_err(|error| failed(&error))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_documents_name_takes_the_extension_of_the_form_chosen() {
        use DocumentKind::{Spreadsheet, Text};
        assert_eq!(
            save_name("Untitled", Spreadsheet, Form::Flat),
            "Untitled.fods"
        );
        assert_eq!(save_name("Untitled", Text, Form::Package), "Untitled.odt");
        assert_eq!(
            save_name("/in/book.fods", Spreadsheet, Form::Package),
            "/in/book.ods"
        );
        assert_eq!(save_name("letter.fodt", Text, Form::Flat), "letter.fodt");
        assert_eq!(
            save_name("v1.2", Text, Form::Package),
            "v1.2.odt",
            "not an extension of ours"
        );
    }

    #[test]
    fn every_starter_opens_as_a_flat_document_of_its_kind_with_its_answers() {
        for starter in &STARTERS {
            let bytes = starter.document(None).unwrap();
            assert_eq!(
                kind(starter.name, &bytes),
                Some(starter.kind),
                "{}",
                starter.title
            );
            assert!(bytes.starts_with(b"<?xml"), "{} is flat", starter.title);
        }
        let answer = |at: usize, locale: Option<&str>, line: &str| {
            let locale = locale.and_then(grind_core::locale::Locale::parse);
            let read = text(STARTERS[at].name, &STARTERS[at].document(locale).unwrap())
                .unwrap()
                .unwrap();
            assert!(read.contains(line), "{line} in\n{read}");
        };
        answer(0, None, "Left over\t535.00\t548.00\t13.00");
        answer(0, Some("de-DE"), "Total costs\t2.615,00\t2.672,00\t-57,00");
        answer(1, None, "Sam\t173.40\t122.03\t51.37");
        answer(1, None, "Total\t366.10\t366.10\t0.00");
    }

    /// A starter's card is two to a row on every welcome screen.
    #[test]
    fn every_starters_detail_fits_its_card() {
        for starter in &STARTERS {
            assert!(starter.detail.chars().count() <= 26, "{}", starter.detail);
        }
    }

    #[test]
    fn a_dropped_picture_goes_into_text_and_a_document_opens() {
        let png = b"\x89PNG\r\n\x1a\n....";
        let text = Some(DocumentKind::Text);
        let sheet = Some(DocumentKind::Spreadsheet);
        assert_eq!(dropped("chart.png", png, text), Dropped::Insert);
        assert_eq!(dropped("chart.png", png, sheet), Dropped::Refuse);
        assert_eq!(dropped("chart.png", png, None), Dropped::Refuse);
        for onto in [text, sheet, None] {
            assert_eq!(dropped("letter.fodt", &flat_text(), onto), Dropped::Open);
            assert_eq!(dropped("notes.md", b"# Notes\n", onto), Dropped::Open);
            assert_eq!(dropped("data.csv", b"a,b\n1,2\n", onto), Dropped::Open);
            assert_eq!(dropped("notes.txt", b"plain", onto), Dropped::Refuse);
        }
        assert_eq!(
            refusal("/home/someone/notes.txt", None),
            "notes.txt is not a document grind opens."
        );
        assert!(refusal("notes.txt", text).contains("picture"));
    }

    fn flat_text() -> Vec<u8> {
        grind_text::write_bytes(&grind_text::Document::default(), grind_core::Form::Flat).unwrap()
    }

    #[test]
    fn a_workbook_is_known_by_its_bytes_and_imports_as_a_spreadsheet() {
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../xlsx/tests/data/sample.xlsx"
        ))
        .unwrap();
        assert!(is_workbook(&bytes));
        assert_eq!(kind("budget.xlsx", &bytes), Some(DocumentKind::Spreadsheet));
        let imported = import("budget.xlsx", &bytes).unwrap().unwrap();
        assert_eq!(imported.kind, DocumentKind::Spreadsheet);
        assert_eq!(imported.name, "budget.fods");
        assert_eq!(
            grind_core::kind(&imported.odf),
            Some(DocumentKind::Spreadsheet)
        );
        let app = grind_sheet::App::new();
        app.open_bytes(&imported.name, &imported.odf).unwrap();
        assert_eq!(
            app.get_viewport(0, 0..1, 0..1).unwrap().text(0, 0),
            Some("Region")
        );
    }

    #[test]
    fn a_word_document_is_known_by_its_bytes_and_imports_as_text() {
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../docx/tests/data/sample.docx"
        ))
        .unwrap();
        assert!(is_word(&bytes));
        assert!(!is_workbook(&bytes), "a document is not a workbook");
        assert_eq!(kind("letter.docx", &bytes), Some(DocumentKind::Text));
        let imported = import("/somewhere/letter.docx", &bytes).unwrap().unwrap();
        assert_eq!(imported.kind, DocumentKind::Text);
        assert_eq!(imported.name, "/somewhere/letter.fodt");
        assert!(
            imported
                .report
                .starts_with("letter.docx, imported from Word")
        );
        let core = grind_text::App::new();
        core.open_bytes(&imported.name, &imported.odf).unwrap();
        assert!(core.outline().iter().any(|h| h.text == "Field Notes"));
    }

    #[test]
    fn a_csv_is_known_by_its_name_only_after_its_bytes() {
        assert!(is_delimited("prices.tsv", b"item\tprice\n"));
        assert!(!is_delimited("prices.txt", b"item\tprice\n"));
        assert!(
            !is_delimited("lying.csv", &flat_text()),
            "ODF bytes are ODF whatever the name"
        );
        let imported = import_file(
            Path::new("/somewhere/prices.csv"),
            b"item,price\nbread,2.5\n",
        )
        .unwrap()
        .unwrap();
        assert_eq!(imported.kind, DocumentKind::Spreadsheet);
        assert_eq!(
            imported.name, "/somewhere/prices.fods",
            "named after its path"
        );
        assert!(imported.report.starts_with("Imported from CSV"));
        assert_eq!(imported.warning, None, "a CSV loses nothing");
        let app = grind_sheet::App::new();
        app.open_bytes(&imported.name, &imported.odf).unwrap();
        assert_eq!(
            app.value_text(0, grind_sheet::Pos::new(1, 1)).unwrap(),
            "2.5"
        );
    }

    #[test]
    fn markdown_opens_as_itself() {
        assert!(is_markdown("notes.md", b"# Hi"));
        assert!(!is_markdown("notes.txt", b"# Hi"));
        assert_eq!(kind("notes.md", b"# Hi"), Some(DocumentKind::Text));
        assert_eq!(import("/somewhere/notes.md", b"# Hi\n\ntext\n"), None);
        let core = grind_text::App::new();
        core.open_bytes("/somewhere/notes.md", b"# Hi\n\ntext\n")
            .unwrap();
        assert_eq!(core.block_count(), 2);
        assert!(core.is_markdown());
    }

    #[test]
    fn text_comes_from_odf_and_from_every_import_in_reading_order() {
        let mut doc = grind_text::Document::empty();
        for line in ["Kontoauszug", "Saldo 1.234,56"] {
            let id = doc.next_id();
            let mut block =
                grind_text::model::Block::new(id, grind_text::model::BlockKind::Paragraph);
            block.runs.push(grind_text::model::Run::plain(line));
            doc.blocks.push(block);
        }
        let odt = grind_text::write_bytes(&doc, grind_core::Form::Package).unwrap();
        assert_eq!(
            text("statement.odt", &odt).unwrap().unwrap(),
            "Kontoauszug\nSaldo 1.234,56"
        );

        let csv = text("prices.csv", b"item,price\nbread,2.5\n,\nmilk\n")
            .unwrap()
            .unwrap();
        let mut lines = csv.lines().skip(1);
        assert_eq!(lines.next(), Some("item\tprice"));
        assert_eq!(lines.next(), Some("bread\t2.5"));
        assert_eq!(lines.next(), Some("milk"), "an empty row is left out");

        let md = text("notes.md", b"# Hi\n\nsome *text*\n").unwrap().unwrap();
        assert_eq!(md, "Hi\nsome text");

        assert_eq!(text("notes.txt", b"plain"), None);
        assert_eq!(text("x.pdf", b"%PDF-1.7"), None);
    }

    #[test]
    fn a_workbooks_text_is_what_its_cells_show() {
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../xlsx/tests/data/sample.xlsx"
        ))
        .unwrap();
        let text = text("budget.xlsx", &bytes).unwrap().unwrap();
        assert!(text.contains("Region"), "{text}");
    }

    #[test]
    fn a_word_documents_text_includes_its_headings() {
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../docx/tests/data/sample.docx"
        ))
        .unwrap();
        let text = text("letter.docx", &bytes).unwrap().unwrap();
        assert!(text.lines().any(|l| l == "Field Notes"), "{text}");
    }

    #[test]
    fn a_file_opens_with_no_window_as_its_own_kind_or_says_why_not() {
        use DocumentKind::{Spreadsheet, Text};
        let sample = |name: &str| Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(name);
        let workbook = sample("xlsx/tests/data/sample.xlsx");
        let path = workbook.clone();
        let opened = std::thread::spawn(move || open(&path, None)).join();
        let opened = opened.unwrap().unwrap();
        assert!(matches!(opened.document, Document::Sheet(doc) if doc.text().contains("Region")));
        let imported = opened.imported.unwrap();
        assert!(imported.name.ends_with("sample.fods"), "{}", imported.name);
        assert!(imported.odf.is_empty(), "read, and let go");

        let guide = open(&sample("doc/user-guide.fodt"), Some(Text)).unwrap();
        assert!(matches!(guide.document, Document::Text(app) if app.block_count() > 10));
        assert_eq!(guide.imported, None, "an ODF document keeps its path");

        let other = open(&workbook, Some(Text)).err().unwrap();
        assert_eq!(other, Unopened::Other(Spreadsheet));
        assert_eq!(other.to_string(), "it is a spreadsheet");

        let dir = std::env::temp_dir().join(format!("grind-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let renamed = dir.join("renamed.fods");
        std::fs::copy(sample("text/tests/data/numbered-list.fodt"), &renamed).unwrap();
        let other = open(&renamed, Some(Spreadsheet)).err();
        assert_eq!(other, Some(Unopened::Other(Text)), "bytes, not the name");
        let broken = dir.join("broken.xlsx");
        let bytes = std::fs::read(&workbook).unwrap();
        std::fs::write(&broken, &bytes[..bytes.len() / 2]).unwrap();
        let plain = dir.join("notes.txt");
        std::fs::write(&plain, b"plain").unwrap();
        for path in [&broken, &plain, &dir.join("missing.fods")] {
            let Err(Unopened::Failed(why)) = open(path, None) else {
                panic!("{} opened", path.display());
            };
            let named = path.display().to_string();
            assert!(!why.is_empty() && !why.contains(&named), "{why}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn odf_and_unknown_bytes_are_not_imported() {
        assert_eq!(import("note.fodt", &flat_text()), None);
        assert_eq!(import("lying.csv", &flat_text()), None);
        assert_eq!(import("notes.txt", b"plain"), None);
        assert_eq!(kind("note.fodt", &flat_text()), Some(DocumentKind::Text));
        assert_eq!(kind("notes.txt", b"plain"), None);
    }

    #[test]
    fn the_user_guide_opens_read_only_as_a_text_document() {
        assert_eq!(grind_core::kind(USER_GUIDE), Some(DocumentKind::Text));
        let app = grind_text::App::new();
        app.open_read_only(USER_GUIDE_NAME, USER_GUIDE).unwrap();
        assert!(app.is_read_only());
        assert!(app.block_count() > 10);
    }

    #[test]
    fn a_title_becomes_a_name_every_file_system_takes() {
        assert_eq!(
            name_from("Budget 2026/27: final?").as_deref(),
            Some("Budget 2026 27 final")
        );
        assert_eq!(
            name_from("  Ferien\tin\nBöblingen. ").as_deref(),
            Some("Ferien in Böblingen")
        );
        assert_eq!(name_from(" ./ "), None);
        let long = name_from(&"word ".repeat(30)).unwrap();
        assert!(long.len() <= 60 && long.ends_with("word"), "{long}");
    }

    #[test]
    fn a_document_is_named_after_its_title_or_what_it_opens_with() {
        use grind_sheet::{Pos, RecalcMode};
        let sheet = grind_sheet::App::new();
        assert_eq!(named_after_sheet(&sheet), None);
        let enter = |row, col, typed| {
            let at = Pos::new(row, col);
            sheet.enter(0, at, typed, RecalcMode::No).unwrap();
        };
        enter(1, 0, "Budget 2026/27");
        enter(3, 0, "Item");
        enter(3, 1, "Cost");
        assert_eq!(named_after_sheet(&sheet).as_deref(), Some("Budget 2026 27"));
        enter(0, 0, "Item");
        enter(0, 1, "Cost");
        assert_eq!(named_after_sheet(&sheet), None, "column headings");

        let text = grind_text::App::new();
        assert_eq!(named_after_text(&text), None);
        text.set_text(0, "Dear all").unwrap();
        assert_eq!(named_after_text(&text).as_deref(), Some("Dear all"));
        let title = grind_core::odf::MetaChanges {
            title: Some("Invitation".to_owned()),
            ..Default::default()
        };
        text.set_meta(&title).unwrap();
        assert_eq!(named_after_text(&text).as_deref(), Some("Invitation"));
    }
}
