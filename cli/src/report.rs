// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the CLI prints. `main.rs` drives the core; this decides how the answer looks.
//!
//! JSON is **untagged**: one bare object, no envelope, because the caller already knows
//! which subcommand it ran. `changed` and `written` are the load-bearing pair — an agent
//! asserts on those rather than parsing prose, which is the whole reason `--format json`
//! exists. `changed` means the command did something; `written` means the disk was touched,
//! and it is false under `--dry-run` and false for a no-op. **A no-op is a success.**

use grind_core::tr;
use std::fmt;

use clap::ValueEnum;
use grind_core::lint::Diagnostic;
use grind_sheet::CellValue;
use grind_sheet::format::Preset;
use grind_sheet::formula::value::format_number;
use grind_sheet::numfmt;
use grind_sheet::style::{CellStyle, EDGES};
use serde::Serialize;

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Format {
    Text,
    Json,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Report {
    Cells(CellsReport),
    Document(DocumentReport),
    /// Boxed: a `CellStyle` and a `Format` together are five times the next variant, and
    /// every command would carry the difference.
    CellStyle(Box<CellStyleReport>),
    Text(TextReport),
    /// A text document's shape — `grind info` over a `.odt`, and every `grind text` command
    /// that writes.
    TextDocument(TextDocumentReport),
    /// What `grind lint` found.
    Lint(LintReport),
    /// What `grind test` ran, and what failed.
    Tests(TestsReport),
    /// What `grind sheet import` carried, and what it did not (`doc/xlsx-import.md`).
    /// Boxed for the reason `CellStyle` is: the fidelity report outgrew every other variant.
    Import(Box<ImportReport>),
    /// What `grind text import` carried, and what it did not (`doc/docx-import.md`).
    TextImport(Box<TextImportReport>),
    /// What `grind text export-pdf` wrote (`doc/pdf-export.md`).
    Pdf(PdfReport),
    /// An export that read an Excel workbook or a Word document: its own report, and the import's.
    Imported {
        #[serde(flatten)]
        report: Exported,
        import: Imported,
    },
    /// `grind licences --list`: one row per third-party component (`doc/third-party.md`).
    Components(Vec<ComponentReport>),
    /// What `grind init` wrote, kept and set (`doc/init.md`).
    Init(crate::init::InitReport),
    /// What changed between two versions of a document.
    Diff(crate::diff::DiffReport),
    /// Two versions of a document merged, or what keeps them from it.
    Merge(crate::merge::MergeReport),
    /// `grind sheet functions`.
    Functions(FunctionsReport),
    /// What a document says about itself (`grind meta`).
    Meta(grind_core::odf::Meta),
    /// `grind settings`.
    Settings(SettingsReport),
    /// `grind settings get`, `set` and `unset`.
    Setting(SettingReport),
    /// `grind sheet dependencies`.
    Dependencies(DependenciesReport),
}

/// What one cell reads and what reads it.
#[derive(Debug, Serialize)]
pub struct DependenciesReport {
    pub cell: String,
    pub reads: Vec<DependencyReport>,
    /// What the cell's formula names that resolves to nothing.
    pub broken: Vec<String>,
    pub read_by: Vec<DependencyReport>,
    /// The conditional formats that read the cell, as `rule-list` numbers them.
    pub rules: Vec<ReaderReport>,
    /// The rules for what a cell accepts that ask it, as `sheet validate` numbers them.
    pub validations: Vec<ReaderReport>,
    /// The charts that draw from it, as `chart-list` numbers them.
    pub charts: Vec<ReaderReport>,
    /// Why cells may be missing; empty when the answer is complete.
    pub incomplete: Vec<String>,
}

/// A conditional format, a validation or a chart: its sheet and its number there.
#[derive(Debug, Serialize)]
pub struct ReaderReport {
    pub sheet: String,
    pub number: usize,
}

#[derive(Debug, Serialize)]
pub struct DependencyReport {
    pub address: String,
    /// What the cell shows; a range has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// The entry holds a cell already on its path, and is not followed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cycle: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub next: Vec<DependencyReport>,
    /// What the formula there names that resolves to nothing, once it is opened.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub broken: Vec<String>,
}

impl DependenciesReport {
    fn print_text(&self) {
        fn broken(names: &[String], depth: usize) {
            for name in names {
                println!("{}{name}\t(refers to nothing)", "  ".repeat(depth));
            }
        }
        fn tree(entries: &[DependencyReport], depth: usize) {
            for entry in entries {
                let mut line = format!("{}{}", "  ".repeat(depth), entry.address);
                if let Some(value) = &entry.value {
                    line = format!("{line}\t{}", value.replace(['\t', '\n'], " "));
                }
                if entry.cycle {
                    line += "\t(cycle)";
                }
                println!("{line}");
                tree(&entry.next, depth + 1);
                broken(&entry.broken, depth + 1);
            }
        }
        println!("reads");
        tree(&self.reads, 1);
        broken(&self.broken, 1);
        println!("read by");
        tree(&self.read_by, 1);
        for rule in &self.rules {
            println!("  conditional format {} on {}", rule.number, rule.sheet);
        }
        for rule in &self.validations {
            println!("  validation {} on {}", rule.number, rule.sheet);
        }
        for chart in &self.charts {
            println!("  chart {} on {}", chart.number, chart.sheet);
        }
        for reason in &self.incomplete {
            println!("incomplete\t{reason}");
        }
    }
}

#[derive(Debug, Serialize)]
pub struct SettingsReport {
    /// Where the file is, whether or not there is one.
    pub file: Option<String>,
    pub settings: Vec<SettingReport>,
    /// What cannot be read, which fails the command.
    pub problems: Vec<String>,
    /// Names that are no setting's.
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct SettingReport {
    pub key: &'static str,
    /// Nothing for a setting that has no value, several for a list.
    pub value: Vec<String>,
    /// `GRIND_…`, the file, a variable of the system's, `account` or `default`.
    pub source: String,
    pub variable: String,
    pub default: &'static str,
    pub about: &'static str,
    /// Text prints the value alone.
    #[serde(skip)]
    pub bare: bool,
}

impl From<&grind_core::Answer> for SettingReport {
    fn from(answer: &grind_core::Answer) -> Self {
        SettingReport {
            key: answer.setting.key,
            value: answer.values.clone(),
            source: answer.source.to_string(),
            variable: answer.setting.variable(),
            default: answer.setting.default,
            about: answer.setting.about,
            bare: false,
        }
    }
}

impl SettingReport {
    fn print_text(&self) {
        let value = self.value.join(",");
        if self.bare {
            println!("{value}");
        } else {
            println!("{}\t{value}\t{}", self.key, self.source);
        }
    }
}

/// The functions `grind sheet functions` lists, and what they amount to.
#[derive(Debug, Serialize)]
pub struct FunctionsReport {
    pub functions: Vec<FunctionReport>,
    /// The conformance claim; standard error in text, so standard output is only the list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coverage: Option<String>,
    /// Text prints every field of a row rather than its name.
    #[serde(skip)]
    pub long: bool,
}

#[derive(Debug, Serialize)]
pub struct FunctionReport {
    pub name: &'static str,
    /// The specification's own syntax line.
    pub syntax: &'static str,
    /// The same call with readable parameter names.
    pub call: String,
    pub category: &'static str,
    pub summary: &'static str,
    pub section: &'static str,
}

/// One third-party component, as `grind licences --list` prints it.
#[derive(Debug, Serialize)]
pub struct ComponentReport {
    pub name: &'static str,
    pub version: &'static str,
    pub licence: &'static str,
    pub copyright: &'static str,
    pub source: &'static str,
    pub kind: &'static str,
}

impl From<&grind_core::third_party::Component> for ComponentReport {
    fn from(c: &grind_core::third_party::Component) -> Self {
        use grind_core::third_party::Kind;
        ComponentReport {
            name: c.name,
            version: c.version,
            licence: c.licence,
            copyright: c.copyright,
            source: c.source,
            kind: match c.kind {
                Kind::Crate => "crate",
                Kind::Font => "font",
                Kind::Text => "text",
                Kind::Runtime => "runtime",
                Kind::Dictionary => "dictionary",
                Kind::Library => "library",
            },
        }
    }
}

/// A PDF export: where it went, and `grind_print::Report` — including what it had to
/// substitute, which is part of the output for the reason [`ImportReport`]'s losses are.
#[derive(Debug, Serialize)]
pub struct PdfReport {
    pub output: String,
    pub pages: usize,
    pub page: PageReport,
    pub substitutions: Vec<PdfSubstitution>,
    pub missing_glyphs: usize,
    pub summary: String,
}

#[derive(Debug, Serialize)]
pub struct PdfSubstitution {
    pub asked: String,
    pub used: String,
    pub compatible: bool,
}

impl PdfReport {
    pub fn new(output: String, report: &grind_print::Report) -> Self {
        PdfReport {
            output,
            pages: report.pages,
            page: PageReport::new(Some(report.page)),
            substitutions: report
                .substitutions
                .iter()
                .map(|s| PdfSubstitution {
                    asked: s.asked.clone(),
                    used: s.used.clone(),
                    compatible: s.compatible,
                })
                .collect(),
            missing_glyphs: report.missing_glyphs,
            summary: report.summary(),
        }
    }
}

/// The fidelity report, which is **part of the output rather than an afterthought**: what a
/// conversion dropped is as important as what it carried, and a converter that lies about it
/// is worse than one that refuses.
#[derive(Debug, Serialize)]
pub struct ImportReport {
    pub input: String,
    pub output: String,
    pub written: bool,
    /// Whether the conversion lost nothing at all — `grind_xlsx::Report::lossless`.
    pub lossless: bool,
    /// `--strict`: a conversion that is not lossless fails, and is not written.
    pub strict: bool,
    /// `transitional`, `strict` or `mixed` — a fact about the file the reader stated rather
    /// than branched on.
    pub flavour: &'static str,
    pub sheets: usize,
    pub cells: usize,
    /// Cells read and not carried, because the import's materialisation bound was reached
    /// (`grind_xlsx::sheet::MAX_CELLS`). Zero for every document that is not enormous; not a
    /// dropped *construct*, since the model could hold them, but a loss all the same.
    pub over_budget: usize,
    pub formulas: usize,
    /// Conditional-format rules carried; one that could not be is in `dropped`.
    pub rules: usize,
    /// Rules for what may be typed into a cell.
    pub validations: usize,
    /// Cells carrying a number format of their own.
    pub formatted: usize,
    /// Number formats that could not be spelled in full, by class and by the number of cells
    /// each class cost. A class that would have misstated the number took the cell's whole
    /// format with it and the cell shows its plain value; the rest took a piece.
    pub formats_lost: Vec<DroppedCount>,
    /// Cells carrying a cell style of their own — a font, fill, border or alignment that
    /// differs from the workbook's default.
    pub styled: usize,
    /// Pieces of the workbook's look the model has no slot for, by class: per cell for a
    /// piece of a cell's style, per track for a zero-size row or column, once per sheet for
    /// panes, an outline or a sheet-wide column width. The label says which.
    pub appearance_lost: Vec<DroppedCount>,
    /// Formulas read and not carried, by the class that stopped each one. The cell kept the
    /// value Excel cached for it, so the document is not wrong — it no longer recalculates
    /// there, which is what this says.
    pub untranslated: Vec<DroppedCount>,
    /// Functions a carried formula names that grind cannot evaluate. Not a loss: the
    /// formula came through intact, and this is a fact about the evaluator.
    pub unknown_functions: Vec<String>,
    /// Every construct the model has no home for, by name and count.
    pub dropped: Vec<DroppedCount>,
    /// Defined names carried into the document.
    pub names: usize,
    /// Defined names that were not, each with the class that stopped it.
    pub names_lost: Vec<NameLost>,
    /// Sheets whose name changed, and to what. Every reference followed.
    pub renamed: Vec<Renamed>,
    /// Namespaces the workbook said a consumer must understand and this one does not. Never
    /// a refusal — in a spreadsheet such a namespace guards a feature rather than the cell
    /// values, and cell values are what an import is for.
    pub must_understand: Vec<String>,
}

/// The reports an export makes.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Exported {
    Text(TextReport),
    Pdf(PdfReport),
}

/// What an export says of the file it imported to read it.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Imported {
    Sheet(Box<ImportReport>),
    Text(Box<TextImportReport>),
}

/// `grind text import`'s report — [`ImportReport`]'s twin for Word, and part of the output for
/// the same reason.
#[derive(Debug, Serialize)]
pub struct TextImportReport {
    pub input: String,
    pub output: String,
    pub written: bool,
    /// Whether the conversion lost nothing at all — `grind_docx::Report::lossless`.
    pub lossless: bool,
    pub strict: bool,
    /// `transitional`, `strict` or `mixed`.
    pub flavour: &'static str,
    /// The blocks of the document written — paragraphs, headings and list items, the ones in
    /// table cells included — which is what every other `grind text` command addresses.
    pub blocks: usize,
    pub paragraphs: usize,
    pub headings: usize,
    pub list_items: usize,
    pub tables: usize,
    pub pictures: usize,
    pub notes: usize,
    pub styles: usize,
    /// Every construct that did not come through, by name and count.
    pub dropped: Vec<TextDropped>,
    pub must_understand: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct TextDropped {
    pub what: String,
    pub count: usize,
}

impl TextImportReport {
    pub fn new(
        input: &str,
        output: &str,
        document: &grind_text::Document,
        report: &grind_docx::Report,
        written: bool,
        strict: bool,
    ) -> Self {
        Self {
            input: input.to_owned(),
            output: output.to_owned(),
            written,
            lossless: report.lossless(),
            strict,
            flavour: match report.flavour {
                grind_docx::Flavour::Transitional => "transitional",
                grind_docx::Flavour::Strict => "strict",
                grind_docx::Flavour::Mixed => "mixed",
            },
            blocks: document.blocks.len(),
            paragraphs: report.paragraphs,
            headings: report.headings,
            list_items: report.list_items,
            tables: report.tables,
            pictures: report.images,
            notes: report.notes,
            styles: report.styles,
            dropped: report
                .dropped
                .iter()
                .map(|(what, count)| TextDropped {
                    what: what.label().to_owned(),
                    count: *count,
                })
                .collect(),
            must_understand: report.must_understand.iter().cloned().collect(),
        }
    }
}

/// What `grind test` ran: every test by name, and each failure with where it failed.
#[derive(Debug, Serialize)]
pub struct TestsReport {
    pub script: String,
    pub passed: usize,
    pub failed: usize,
    pub tests: Vec<TestOutcome>,
}

#[derive(Debug, Serialize)]
pub struct TestOutcome {
    pub name: String,
    pub passed: bool,
    /// `model.rhai:12:5: expected 781, got 780` — the shape a compiler prints, so an editor's
    /// error parser can jump to it. Absent when the test passed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
}

impl TestsReport {
    pub fn new(script: &str, tests: &grind_build::test::Tests) -> Self {
        let tests: Vec<TestOutcome> = tests
            .outcomes
            .iter()
            .map(|outcome| TestOutcome {
                name: outcome.name.clone(),
                passed: outcome.failure.is_none(),
                failure: outcome.failure.as_ref().map(ToString::to_string),
            })
            .collect();
        TestsReport {
            script: script.to_owned(),
            passed: tests.iter().filter(|t| t.passed).count(),
            failed: tests.iter().filter(|t| !t.passed).count(),
            tests,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct NameLost {
    pub name: String,
    pub why: String,
}

#[derive(Debug, Serialize)]
pub struct Renamed {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Serialize)]
pub struct DroppedCount {
    pub what: String,
    pub count: usize,
}

impl ImportReport {
    pub fn new(
        input: &str,
        output: &str,
        document: &grind_sheet::model::Document,
        report: &grind_xlsx::Report,
        written: bool,
        strict: bool,
    ) -> Self {
        Self {
            input: input.to_owned(),
            output: output.to_owned(),
            written,
            lossless: report.lossless(),
            strict,
            flavour: match report.flavour {
                grind_xlsx::Flavour::Transitional => "transitional",
                grind_xlsx::Flavour::Strict => "strict",
                grind_xlsx::Flavour::Mixed => "mixed",
            },
            sheets: document.sheets.len(),
            cells: report.cells,
            over_budget: report.over_budget,
            formulas: report.formulas,
            rules: report.rules,
            validations: report.validations,
            formatted: report.formatted,
            formats_lost: report
                .formats_lost
                .iter()
                .map(|(class, count)| DroppedCount {
                    what: class.label().to_owned(),
                    count: *count,
                })
                .collect(),
            styled: report.styled,
            appearance_lost: report
                .appearance_lost
                .iter()
                .map(|(class, count)| DroppedCount {
                    what: class.label().to_owned(),
                    count: *count,
                })
                .collect(),
            untranslated: report
                .refused
                .iter()
                .map(|(class, count)| DroppedCount {
                    what: class.label().to_owned(),
                    count: *count,
                })
                .collect(),
            unknown_functions: report.unknown_functions.iter().cloned().collect(),
            dropped: report
                .dropped
                .iter()
                .map(|(what, count)| DroppedCount {
                    what: what.label().to_owned(),
                    count: *count,
                })
                .collect(),
            names: report.names,
            names_lost: report
                .names_lost
                .iter()
                .map(|(name, why)| NameLost {
                    name: name.clone(),
                    why: why.label().to_owned(),
                })
                .collect(),
            renamed: report
                .renamed
                .iter()
                .map(|(from, to)| Renamed {
                    from: from.clone(),
                    to: to.clone(),
                })
                .collect(),
            must_understand: report.must_understand.iter().cloned().collect(),
        }
    }
}

/// `get` and `view`.
#[derive(Debug, Serialize)]
pub struct CellsReport {
    pub path: String,
    pub sheet: String,
    /// Which of a cell's spellings the *text* output prints. Not serialised: JSON carries
    /// every one of them and lets the caller pick.
    #[serde(skip)]
    pub shown: Shown,
    /// Row-major, one entry per cell in the requested rectangle.
    pub cells: Vec<Cell>,
    pub rows: u32,
    pub cols: u32,
}

#[derive(Debug, Serialize)]
pub struct Cell {
    #[serde(rename = "ref")]
    pub address: String,
    /// The stored value, spelled the way the file stores it. A script computing with a
    /// cell wants this one, whatever the document's number format says.
    pub value: String,
    /// What the cell *displays*, its number format applied — the same text a spreadsheet
    /// would show in that cell.
    pub text: String,
    #[serde(rename = "type")]
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
    /// The same formula read through the document's names — `=tax_rate*subtotal` where
    /// `formula` says `=[.B2]*[.B7]` (`doc/view-modes.md` §3.3). Present only when `--names`
    /// asked for it, because it costs the document-wide analysis that resolves them.
    ///
    /// A separate field rather than a different spelling of `formula`: one is what the file
    /// stores and the other is a reading of it, and a consumer that wants the source must
    /// not have to know which flags produced its input.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub named_formula: Option<String>,
    /// What the cell *is* — `doc/view-modes.md`'s role, present only when it was asked for.
    /// Deriving one costs a document-wide analysis, so a plain `view` does not pay for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<&'static str>,
    /// The named expression bound to this cell, when one is (`--names`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// What `lint` finds wrong with this cell, worst first (`--findings`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub findings: Vec<Finding>,
}

/// One lint finding on one cell.
#[derive(Debug, Serialize)]
pub struct Finding {
    pub rule: &'static str,
    pub severity: grind_core::lint::Severity,
    pub message: String,
}

/// Which column of a cell the text output prints — one per line of `view`, tab-separated.
///
/// JSON is unaffected: it carries every spelling the read produced, and this is only which
/// one a terminal gets. Being an enum rather than a pile of booleans is what makes the
/// flags mutually exclusive by construction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shown {
    /// What the cell displays, its number format applied.
    #[default]
    Text,
    /// The stored value, as the file spells it (`--raw`).
    Value,
    /// `doc/view-modes.md`'s role (`--roles`).
    Role,
    /// The name bound to the cell, or nothing (`--names`).
    Name,
    /// The formula source, or nothing (`--formulas`).
    Formula,
    /// The rules `lint` finds broken in the cell, or nothing (`--findings`).
    Findings,
}

/// Every mutating command, plus `new` and `info`.
#[derive(Debug, Serialize)]
pub struct DocumentReport {
    pub path: String,
    /// What kind of document this is — `"spreadsheet"`, `"text document"`.
    ///
    /// Only `grind info` fills it in. Every other report comes from a command that already
    /// named the kind by being under `grind sheet`, and printing it there would put a word
    /// nobody asked for at the top of every `set`. Skipped in JSON when absent for the same
    /// reason `stale` is: a field every consumer has to ignore is worse than no field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<&'static str>,
    pub changed: bool,
    pub written: bool,
    /// Formula cells whose cached value a recalculation would change — a document that
    /// disagrees with itself. Editing a cell a formula reads does this without touching the
    /// formula's own cell, and ODF has no dirty bit to write, so it has to be *reported*.
    /// Zero for the overwhelmingly common case, and `#[serde(skip_serializing_if)]` keeps it
    /// out of the JSON then rather than adding a field every consumer has to ignore.
    #[serde(skip_serializing_if = "is_zero")]
    pub stale: usize,
    pub sheets: Vec<SheetInfo>,
    pub names: Vec<Name>,
    /// The document's own locale, as a tag (`de-DE`) — how it spells its numbers. Absent from
    /// the JSON, and from the text, when the document states none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    pub can_undo: bool,
    pub can_redo: bool,
    /// What an undo would take back, as a menu names it — `Typing in B4`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undo: Option<String>,
    /// What a redo would bring back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redo: Option<String>,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if hands the field over by reference"
)]
fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if hands the field over by reference"
)]
fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

#[derive(Debug, Serialize)]
pub struct SheetInfo {
    pub name: String,
    pub rows: u32,
    pub cols: u32,
    pub formulas: usize,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub frozen_rows: u32,
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub frozen_cols: u32,
}

#[derive(Debug, Serialize)]
pub struct Name {
    pub name: String,
    pub expression: String,
}

/// `style --show` and `format --show` — how one cell looks, and how its value is spelled.
///
/// One report for both because a shell reading either wants the same shape, and because the
/// two travel on one `style:style` in the file. JSON carries the structures themselves — a
/// picker restoring its state wants the fields, not prose — and the text form is one
/// `key<TAB>value` line per thing that is set, which is `sheet format`'s own flags for a
/// format and ODF's own attribute names for a style.
#[derive(Debug, Serialize)]
pub struct CellStyleReport {
    pub path: String,
    pub sheet: String,
    #[serde(rename = "ref")]
    pub address: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<CellStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<numfmt::Format>,
}

/// `fmt` and `functions` — output that is not about a document.
#[derive(Debug, Serialize)]
pub struct TextReport {
    pub lines: Vec<String>,
}

/// What a text document is and what is in it.
///
/// A separate variant rather than fields bolted onto [`DocumentReport`]: a spreadsheet has
/// sheets and a text document has an outline, and a struct carrying both with one half always
/// empty is a shape that lies to whichever consumer reads it second.
#[derive(Debug, Serialize)]
pub struct TextDocumentReport {
    pub path: String,
    /// Present only for `grind info`, for the reason [`DocumentReport::kind`] gives.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<&'static str>,
    pub changed: bool,
    pub written: bool,
    pub blocks: usize,
    pub words: usize,
    pub characters: usize,
    pub headings: usize,
    /// [`grind_text::Counts::reading_minutes`].
    pub reading_minutes: usize,
    pub bookmarks: Vec<String>,
    /// The page it prints on. Only `grind info` fills it in, for the reason [`Self::kind`] gives.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<PageReport>,
    pub can_undo: bool,
    pub can_redo: bool,
    /// What an undo would take back, as a menu names it — `Typing in B4`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undo: Option<String>,
    /// What a redo would bring back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redo: Option<String>,
}

/// The page a text document prints on (`doc/pdf-export.md`).
#[derive(Debug, Serialize)]
pub struct PageReport {
    /// The ISO 216 name when it is one (`"A4"`), either way up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub width_mm: f64,
    pub height_mm: f64,
    /// Top, bottom, left, right.
    pub margins_mm: [f64; 4],
    /// Whether the document states this page. `false` is the A4 it gets when it states none.
    pub stated: bool,
}

impl PageReport {
    pub fn new(page: Option<grind_core::page::PageGeometry>) -> Self {
        let geometry = page.unwrap_or_default();
        // Hundredths of a millimetre: enough to tell 210 from 210.01, and short enough not to
        // print the float noise an inch-to-millimetre conversion leaves behind.
        let round = |mm: f64| (mm * 100.0).round() / 100.0;
        PageReport {
            name: geometry.iso_name(),
            width_mm: round(geometry.width),
            height_mm: round(geometry.height),
            margins_mm: [geometry.top, geometry.bottom, geometry.left, geometry.right].map(round),
            stated: page.is_some(),
        }
    }
}

/// `grind lint`, for either application.
///
/// One shape whichever kind of document was linted: `main.rs` picks the rules by reading the
/// file's kind, and a diagnostic is already document-type-neutral (`grind_core::lint`). So a
/// consumer of `--format json` parses one thing and a shell renders one thing.
#[derive(Debug, Serialize)]
pub struct LintReport {
    pub path: String,
    pub diagnostics: Vec<Diagnostic>,
    /// Whether looking stopped at `grind_core::lint::MAX_DIAGNOSTICS`. Serialised always,
    /// because a consumer that reports "clean" has to know the list is complete.
    pub truncated: bool,
    pub errors: usize,
    pub warnings: usize,
    pub hints: usize,
}

impl LintReport {
    /// Whether this is a failure — what `grind lint`'s exit status is made of.
    ///
    /// Errors only. A warning is a document saying something it probably did not mean and a
    /// hint is house style; gating CI on either would mean nobody could turn the rule on for
    /// an existing document, which is how a linter ends up permanently disabled.
    pub fn failed(&self) -> bool {
        self.errors > 0
    }
}

impl Report {
    /// This report, with the import's beside it when what was exported had to be imported first.
    pub fn with(self, import: Option<Imported>) -> Report {
        let (report, import) = match (self, import) {
            (Report::Text(text), Some(import)) => (Exported::Text(text), import),
            (Report::Pdf(pdf), Some(import)) => (Exported::Pdf(pdf), import),
            (report, _) => return report,
        };
        Report::Imported { report, import }
    }

    /// Whether the command found something that should fail a script. `lint` does on an
    /// error-severity finding, `test` on a failed test, and `sheet import --strict` on any loss; every other report here
    /// is the result of an operation that either worked or returned an `Err`, and a no-op is a
    /// success.
    pub fn failed(&self) -> bool {
        matches!(self, Report::Lint(lint) if lint.failed())
            || matches!(self, Report::Tests(tests) if tests.failed > 0)
            || matches!(self, Report::Diff(diff) if diff.failed())
            || matches!(self, Report::Merge(merge) if merge.failed())
            || matches!(self, Report::Settings(settings) if !settings.problems.is_empty())
            || self.import_refused()
    }

    fn import_refused(&self) -> bool {
        if matches!(self, Report::Import(import) if import.strict && !import.lossless) {
            return true;
        }
        if matches!(self, Report::TextImport(import) if import.strict && !import.lossless) {
            return true;
        }
        false
    }

    pub fn print(&self, format: Format) {
        match format {
            Format::Json => println!(
                "{}",
                serde_json::to_string(self).expect("report is serializable")
            ),
            Format::Text => self.print_text(),
        }
    }

    fn print_text(&self) {
        match self {
            // Tab-separated and nothing else, so `view` composes with cut, awk and friends.
            // One cell prints as one bare field, which is what `get` wants.
            Report::Cells(cells) => {
                for row in cells.cells.chunks(cells.cols.max(1) as usize) {
                    let line: Vec<std::borrow::Cow<'_, str>> = row
                        .iter()
                        .map(|c| match cells.shown {
                            Shown::Text => c.text.as_str().into(),
                            Shown::Value => c.value.as_str().into(),
                            Shown::Role => c.role.unwrap_or_default().into(),
                            Shown::Name => c.name.as_deref().unwrap_or_default().into(),
                            // `--formulas --names` prints the reading; `--formulas` alone
                            // prints the source.
                            Shown::Formula => c
                                .named_formula
                                .as_deref()
                                .or(c.formula.as_deref())
                                .unwrap_or_default()
                                .into(),
                            Shown::Findings => c
                                .findings
                                .iter()
                                .map(|f| f.rule)
                                .collect::<Vec<_>>()
                                .join(",")
                                .into(),
                        })
                        .collect();
                    println!("{}", line.join("\t"));
                }
            }
            Report::Document(doc) => {
                if let Some(kind) = doc.kind {
                    println!("{kind}");
                }
                if let Some(locale) = &doc.locale {
                    println!("locale\t{locale}");
                }
                for sheet in &doc.sheets {
                    let frozen = match (sheet.frozen_rows, sheet.frozen_cols) {
                        (0, 0) => String::new(),
                        (rows, cols) => format!("\tfrozen {rows} rows {cols} cols"),
                    };
                    println!(
                        "{}\t{} rows\t{} cols\t{} formulas{}{frozen}",
                        sheet.name,
                        sheet.rows,
                        sheet.cols,
                        sheet.formulas,
                        if sheet.hidden { "\thidden" } else { "" }
                    );
                }
                for name in &doc.names {
                    println!("{}\t{}", name.name, name.expression);
                }
                println!(
                    "{}{}{}{}{}",
                    doc.path,
                    if doc.changed {
                        ""
                    } else {
                        tr!("  (no change)")
                    },
                    if doc.written {
                        ""
                    } else {
                        tr!("  (not written)")
                    },
                    doc.undo
                        .as_ref()
                        .map_or(String::new(), |name| tr!("  undo: {step}", step = name)),
                    doc.redo
                        .as_ref()
                        .map_or(String::new(), |name| tr!("  redo: {step}", step = name)),
                );
            }
            Report::CellStyle(cell) => {
                for (key, value) in describe(cell) {
                    println!("{key}\t{value}");
                }
            }
            Report::Text(text)
            | Report::Imported {
                report: Exported::Text(text),
                ..
            } => {
                for line in &text.lines {
                    println!("{line}");
                }
            }
            Report::Init(init) => init.print_text(),
            Report::Meta(meta) => {
                for (label, value) in meta.rows() {
                    println!(
                        "{}\t{}",
                        label.to_lowercase(),
                        value.replace(['\t', '\n'], " ")
                    );
                }
            }
            Report::Settings(report) => {
                for setting in &report.settings {
                    setting.print_text();
                }
                for line in report.problems.iter().chain(&report.warnings) {
                    eprintln!("grind: {line}");
                }
            }
            Report::Setting(setting) => setting.print_text(),
            Report::Dependencies(report) => report.print_text(),
            Report::Diff(diff) => diff.print_text(),
            Report::Merge(merge) => merge.print_text(),
            Report::Functions(report) => {
                for f in &report.functions {
                    if report.long {
                        println!(
                            "{}\t{}\t{}\t{}\t§{}",
                            f.syntax, f.call, f.category, f.summary, f.section
                        );
                    } else {
                        println!("{}", f.name);
                    }
                }
                if let Some(coverage) = &report.coverage {
                    eprintln!("{coverage}");
                }
            }
            Report::Components(components) => {
                for c in components {
                    println!("{}\t{}\t{}\t{}", c.name, c.version, c.licence, c.source);
                }
            }
            Report::Pdf(pdf)
            | Report::Imported {
                report: Exported::Pdf(pdf),
                ..
            } => {
                println!("{}", pdf.summary);
                println!("{}", pdf.output);
            }
            // The losses first and the counts last, because what a conversion dropped is the
            // half a person has to decide about.
            Report::Import(import) => {
                for dropped in &import.dropped {
                    println!("dropped\t{}\t{}", dropped.count, dropped.what);
                }
                for class in &import.formats_lost {
                    println!("format\t{}\t{}", class.count, class.what);
                }
                for class in &import.appearance_lost {
                    println!("look\t{}\t{}", class.count, class.what);
                }
                for class in &import.untranslated {
                    println!("untranslated\t{}\t{}", class.count, class.what);
                }
                for lost in &import.names_lost {
                    println!("name lost\t{}\t{}", lost.name, lost.why);
                }
                for renamed in &import.renamed {
                    println!("renamed\t{}\t{}", renamed.from, renamed.to);
                }
                if import.over_budget > 0 {
                    println!("over budget\t{}\tcells", import.over_budget);
                }
                for name in &import.unknown_functions {
                    println!("unknown function\t{name}");
                }
                for namespace in &import.must_understand {
                    println!("not understood\t{namespace}");
                }
                println!(
                    "{} -> {}{}",
                    import.input,
                    import.output,
                    match (import.written, import.strict && !import.lossless) {
                        (true, _) => "",
                        (false, true) => " (--strict: something was lost, nothing written)",
                        (false, false) => " (dry run, nothing written)",
                    }
                );
                println!(
                    "{} sheets\t{} cells\t{} formulas\t{} formatted\t{} styled\t{}",
                    import.sheets,
                    import.cells,
                    import.formulas,
                    import.formatted,
                    import.styled,
                    import.flavour
                );
            }
            Report::TextImport(import) => {
                for dropped in &import.dropped {
                    println!("dropped\t{}\t{}", dropped.count, dropped.what);
                }
                for namespace in &import.must_understand {
                    println!("not understood\t{namespace}");
                }
                println!(
                    "{} -> {}{}",
                    import.input,
                    import.output,
                    match (import.written, import.strict && !import.lossless) {
                        (true, _) => "",
                        (false, true) => " (--strict: something was lost, nothing written)",
                        (false, false) => " (dry run, nothing written)",
                    }
                );
                println!(
                    "{} blocks\t{} paragraphs\t{} headings\t{} list items\t{} tables\t{} pictures\t{} notes\t{} styles\t{}",
                    import.blocks,
                    import.paragraphs,
                    import.headings,
                    import.list_items,
                    import.tables,
                    import.pictures,
                    import.notes,
                    import.styles,
                    import.flavour
                );
            }
            // One line per test, `cargo test`'s shape, and each failure's location on its own
            // line in a compiler's, so an editor can jump to the assertion.
            Report::Tests(tests) => {
                for test in &tests.tests {
                    match &test.failure {
                        None => println!("ok\t{}", test.name),
                        Some(failure) => {
                            println!("FAILED\t{}", test.name);
                            println!("  {failure}");
                        }
                    }
                }
                println!(
                    "{}: {} passed, {} failed",
                    tests.script, tests.passed, tests.failed
                );
            }
            // One diagnostic per line, in the shape every compiler prints — so an editor's
            // error parser and a person reading a terminal both already understand it.
            Report::Lint(lint) => {
                // `file:line:col: ` in front when the file spelled the address — a `.grind` —
                // which is the compiler's shape an editor's error parser already reads. The
                // address stays after it: it is what a person types back at `grind`.
                for diagnostic in &lint.diagnostics {
                    match diagnostic.location {
                        Some(at) => {
                            println!("{}:{}:{}: {diagnostic}", lint.path, at.line, at.column);
                        }
                        None => println!("{diagnostic}"),
                    }
                }
                if lint.truncated {
                    println!(
                        "{}",
                        tr!(
                            "(stopped after {count} findings)",
                            count = lint.diagnostics.len()
                        )
                    );
                }
                println!(
                    "{}: {}",
                    lint.path,
                    if lint.diagnostics.is_empty() {
                        tr!("no problems found").to_owned()
                    } else {
                        tr!(
                            "{errors} error(s), {warnings} warning(s), {hints} hint(s)",
                            errors = lint.errors,
                            warnings = lint.warnings,
                            hints = lint.hints
                        )
                    }
                );
            }
            Report::TextDocument(doc) => {
                if let Some(kind) = doc.kind {
                    println!("{kind}");
                }
                println!(
                    "{} blocks\t{} headings\t{} words\t{} characters\t{} min read",
                    doc.blocks, doc.headings, doc.words, doc.characters, doc.reading_minutes
                );
                for name in &doc.bookmarks {
                    println!("#{name}");
                }
                if let Some(page) = &doc.page {
                    let [top, bottom, left, right] = page.margins_mm;
                    println!(
                        "page\t{}\t{} × {} mm\tmargins {top} {bottom} {left} {right} mm{}",
                        page.name.as_deref().unwrap_or("custom"),
                        page.width_mm,
                        page.height_mm,
                        if page.stated { "" } else { "\t(default)" },
                    );
                }
                println!(
                    "{}{}{}{}{}",
                    doc.path,
                    if doc.changed {
                        ""
                    } else {
                        tr!("  (no change)")
                    },
                    if doc.written {
                        ""
                    } else {
                        tr!("  (not written)")
                    },
                    doc.undo
                        .as_ref()
                        .map_or(String::new(), |name| tr!("  undo: {step}", step = name)),
                    doc.redo
                        .as_ref()
                        .map_or(String::new(), |name| tr!("  redo: {step}", step = name)),
                );
            }
        }
    }
}

/// A `--show` report as `key<TAB>value` lines — only what is actually set, so a plain cell
/// prints nothing at all and a script can test for that.
///
/// A style prints under ODF's own attribute names, because those are what the fields *are*
/// (`core/src/style.rs`). A format prints under `sheet format`'s flag names, because those
/// are what recreates it — and `preset` says whether they can: a document may hold a format
/// this vocabulary cannot build (`DD.MM.YYYY`, a two-branch currency), and reporting its
/// decimals as though `sheet format` would reproduce it would be a lie.
fn describe(cell: &CellStyleReport) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut set =
        |key: &str, value: &dyn fmt::Display| out.push((key.to_owned(), value.to_string()));

    if let Some(format) = &cell.format {
        let (kind, decimals, grouping, symbol) = format.preset_params();
        let preset = Preset::of(Some(format));
        let named = match preset {
            Some(named @ (Preset::Duration | Preset::Fraction)) => Some(format!("{named:?}")),
            _ => None,
        };
        set(
            "kind",
            &named
                .as_ref()
                .map_or_else(|| format!("{kind:?}"), Clone::clone)
                .to_lowercase(),
        );
        // The three numeric families are the ones whose digits and separators mean anything.
        if named.is_none()
            && matches!(
                kind,
                numfmt::Kind::Number | numfmt::Kind::Percentage | numfmt::Kind::Currency
            )
        {
            set("decimals", &decimals);
            set("grouping", &grouping);
        }
        if !symbol.is_empty() {
            set("symbol", &symbol);
        }
        if let Some(locale) = &format.locale {
            set("locale", &locale.tag());
        }
        if !format.maps.is_empty() {
            set("branches", &format.maps.len());
        }
        set("preset", &preset.is_some());
    }

    if let Some(style) = &cell.style {
        for (key, value) in [
            ("fo:font-weight", &style.font_weight),
            ("fo:font-style", &style.font_style),
            ("fo:font-size", &style.font_size),
            ("fo:color", &style.color),
            ("fo:background-color", &style.background),
            ("fo:text-align", &style.align),
            ("style:vertical-align", &style.vertical_align),
            ("fo:wrap-option", &style.wrap),
            ("style:text-underline-style", &style.underline),
            ("style:text-line-through-style", &style.line_through),
            ("fo:margin-left", &style.indent),
            ("style:rotation-angle", &style.rotation),
        ] {
            if let Some(value) = value {
                set(key, value);
            }
        }
        // The shorthand when the edges agree, and the four attributes when they do not —
        // which is how the file spells it either way.
        match style.uniform_border() {
            Some(border) => set("fo:border", &border),
            None => {
                for (edge, value) in EDGES.iter().zip(&style.borders) {
                    if let Some(value) = value {
                        set(&format!("fo:border-{edge}"), value);
                    }
                }
            }
        }
    }
    out
}

/// A cell as text. Numbers go through the formula engine's own formatter rather than `{}`,
/// so the CLI shows the same 15 significant digits the writer will store.
pub fn show(value: &CellValue) -> String {
    match value {
        CellValue::Empty => String::new(),
        CellValue::Number(n) => format_number(*n),
        CellValue::Text(s) => s.clone(),
        CellValue::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_owned(),
    }
}

/// The value type, named as ODF names it — `office:value-type`, not a Rust variant.
pub fn kind(value: &CellValue) -> &'static str {
    match value {
        CellValue::Empty => "empty",
        CellValue::Number(_) => "float",
        CellValue::Text(_) => "string",
        CellValue::Bool(_) => "boolean",
    }
}
